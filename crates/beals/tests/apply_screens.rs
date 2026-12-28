//! The first and the last screen of `apply`: choosing templates and the review.

use std::collections::BTreeMap;

use beals::dry_run::Change;
use beals::flow::{Head, Offer, Review, Setting, Verdict};
use beals::merge::{Note, NoteKind};
use beals::tui::pick::{PickOutcome, Picker};
use beals::tui::review::{ReviewOutcome, Reviewer};
use ratatui::backend::TestBackend;
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::{Frame, Terminal};

fn key(code: KeyCode) -> KeyEvent {
    KeyEvent::new(code, KeyModifiers::NONE)
}

fn screen(width: u16, height: u16, draw: impl Fn(&mut Frame)) -> String {
    let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
    terminal.draw(|frame| draw(frame)).unwrap();
    let buffer = terminal.backend().buffer();
    let row = |y| {
        (0..width)
            .map(|x| buffer[(x, y)].symbol())
            .collect::<String>()
    };
    (0..height).map(row).collect::<Vec<_>>().join("\n")
}

fn offers() -> [Offer<'static>; 3] {
    [("a", false), ("b", true), ("c", false)].map(|(name, applied)| Offer {
        name,
        about: "what it is for",
        applied,
    })
}

#[test]
fn templates_are_chosen_in_order_but_not_one_that_is_applied() {
    let (head, offers) = (Head::default(), offers());
    let mut p = Picker::new(&head, &offers, &[]);
    for code in [
        KeyCode::Down,
        KeyCode::Char(' '), // `b`, applied
        KeyCode::Down,
        KeyCode::Char(' '),
        KeyCode::Up,
        KeyCode::Up,
        KeyCode::Char(' '),
    ] {
        assert!(p.key(key(code)).is_none());
    }
    let shown = screen(80, 20, |frame| p.render(frame));
    for part in ["[2] a", "✓  b  applied already", "[1] c", "apply these 2"] {
        assert!(shown.contains(part), "{part}: {shown}");
    }
    let Some(PickOutcome::Done(names)) = p.key(key(KeyCode::Enter)) else {
        panic!("done")
    };
    assert_eq!(names, ["c", "a"]);
}

#[test]
fn enter_applies_the_highlighted_template_if_none_is_chosen() {
    let (head, offers) = (Head::default(), offers());
    let mut p = Picker::new(&head, &offers, &[]);
    p.key(key(KeyCode::Down));
    assert!(p.key(key(KeyCode::Enter)).is_none(), "applied already");
    p.key(key(KeyCode::Down));
    let done = p.key(key(KeyCode::Enter));
    assert!(matches!(done, Some(PickOutcome::Done(names)) if names == ["c"]));
}

#[test]
fn the_picker_asks_before_it_drops_a_choice() {
    let (head, offers) = (Head::default(), offers());
    let mut p = Picker::new(&head, &offers, &[]);
    let quit = p.key(key(KeyCode::Esc));
    assert!(matches!(quit, Some(PickOutcome::Cancelled)));
    let mut p = Picker::new(&head, &offers, &["a".to_owned()]);
    assert!(p.key(key(KeyCode::Esc)).is_none());
    assert!(screen(80, 20, |frame| p.render(frame)).contains("Quit?"));
    let quit = p.key(key(KeyCode::Char('y')));
    assert!(matches!(quit, Some(PickOutcome::Cancelled)));
}

fn review() -> Review {
    let change = |path: &str, before: Option<&str>| Change {
        path: path.to_owned(),
        before: before.map(|text| text.as_bytes().to_vec()),
        after: b"new".to_vec(),
    };
    Review {
        head: Head {
            command: "apply",
            project: "demo".to_owned(),
            steps: vec!["rust".to_owned(), "review".to_owned()],
            at: 1,
            back: true,
            ..Head::default()
        },
        settings: vec![Setting {
            template: "rust".to_owned(),
            name: "gui".to_owned(),
            value: "yes".to_owned(),
            from: Some("other".to_owned()),
        }],
        asked: 6,
        changes: vec![change("a.toml", None), change("b.toml", Some("old"))],
        writers: BTreeMap::from([("a.toml".to_owned(), vec!["rust".to_owned()])]),
        notes: vec![Note {
            kind: NoteKind::Skipped,
            path: "c.toml".to_owned(),
            detail: "it exists".to_owned(),
        }],
        blocked: None,
    }
}

#[test]
fn the_review_lists_settings_and_files_and_only_y_writes() {
    let review = review();
    let mut r = Reviewer::new(&review);
    let shown = screen(100, 30, |frame| r.render(frame));
    for part in [
        "✓ rust   ▸ review (step 2 of 2)",
        "not the default: 1 of 6",
        "gui = yes   < from other",
        "Files: 1 new, 1 changed",
        "+ new      ├ a.toml  rust",
        "~ changed  └ b.toml",
        "= skipped  c.toml: it exists",
        "y write 2 files",
    ] {
        assert!(shown.contains(part), "{part}: {shown}");
    }
    assert!(r.key(key(KeyCode::Enter)).is_none());
    let yes = r.key(key(KeyCode::Char('y')));
    assert!(matches!(yes, Some(ReviewOutcome::Verdict(Verdict::Write))));
    let back = r.key(key(KeyCode::Esc));
    assert!(matches!(back, Some(ReviewOutcome::Verdict(Verdict::Back))));
    assert!(matches!(
        r.key(key(KeyCode::Char('d'))),
        Some(ReviewOutcome::Diff)
    ));
}

#[test]
fn a_blocked_review_says_why_and_cannot_write() {
    let mut review = review();
    review.blocked = Some("nothing written: git cannot restore b.toml".to_owned());
    for dry_run in [false, true] {
        review.head.dry_run = dry_run;
        let mut r = Reviewer::new(&review);
        for (width, height) in [(100, 30), (60, 10)] {
            let shown = screen(width, height, |frame| r.render(frame));
            assert!(
                shown.contains("Cannot write yet: git cannot restore"),
                "{shown}"
            );
            assert!(shown.contains("r check again"), "{shown}");
        }
        assert!(r.key(key(KeyCode::Char('y'))).is_none());
        assert!(r.key(key(KeyCode::Enter)).is_none());
        let again = r.key(key(KeyCode::Char('r')));
        assert!(matches!(
            again,
            Some(ReviewOutcome::Verdict(Verdict::Again))
        ));
    }
}

#[test]
fn a_dry_run_ends_with_enter_and_never_offers_to_write() {
    let mut review = review();
    review.head.dry_run = true;
    let mut r = Reviewer::new(&review);
    let shown = screen(100, 30, |frame| r.render(frame));
    assert!(shown.contains("DRY RUN: writes nothing"), "{shown}");
    assert!(!shown.contains("y write"), "{shown}");
    assert!(r.key(key(KeyCode::Char('y'))).is_none());
    assert!(r.key(key(KeyCode::Enter)).is_some());
}

#[test]
fn a_long_review_scrolls_to_its_end_and_says_there_is_more() {
    let mut review = review();
    let file = review.changes[0].clone();
    review.changes = (0..60)
        .map(|n| Change {
            path: format!("f{n}."),
            ..file.clone()
        })
        .collect();
    let mut r = Reviewer::new(&review);
    let shown = screen(80, 20, |frame| r.render(frame));
    assert!(shown.contains("more below"), "{shown}");
    r.key(key(KeyCode::End));
    let shown = screen(80, 20, |frame| r.render(frame));
    assert!(
        shown.contains("c.toml") && !shown.contains("more below"),
        "{shown}"
    );
}

#[test]
fn the_files_of_the_review_are_a_tree_of_their_folders() {
    let mut review = review();
    let file = review.changes[0].clone();
    // The lock comes last in a plan, and `a-b` sorts between `a` and `a/`.
    let paths = ["a/b/c.md", "a/d.md", "a-b", "z.toml", ".config/beals.lock"];
    review.changes = paths
        .map(|path| Change {
            path: path.to_owned(),
            ..file.clone()
        })
        .to_vec();
    let r = Reviewer::new(&review);
    let shown = screen(80, 30, |frame| r.render(frame));
    let lines = shown.lines().map(|line| line.trim_matches(['│', ' ']));
    let files = lines.skip_while(|line| !line.starts_with("Files:")).skip(1);
    let files: Vec<&str> = files.take(8).collect();
    assert_eq!(
        files,
        [
            "├ .config/",
            "+ new      │ └ beals.lock",
            "├ a/",
            "├ b/",
            "+ new      │ │ └ c.md",
            "+ new      │ └ d.md",
            "+ new      ├ a-b",
            "+ new      └ z.toml",
        ]
    );
}
