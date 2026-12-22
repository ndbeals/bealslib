use beals::tui::diff::{Viewer, files};
use ratatui::Terminal;
use ratatui::backend::TestBackend;
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use ratatui::text::Text;

fn press(v: &mut Viewer, code: KeyCode) -> Option<()> {
    v.key(KeyEvent::new(code, KeyModifiers::NONE))
}

fn screen(v: &Viewer) -> String {
    let mut terminal = Terminal::new(TestBackend::new(60, 13)).unwrap();
    terminal.draw(|frame| v.render(frame)).unwrap();
    let buffer = terminal.backend().buffer();
    let row = |y| (0..60).map(|x| buffer[(x, y)].symbol()).collect::<String>();
    (0..13).map(row).collect::<Vec<_>>().join("\n")
}

fn viewer() -> Viewer {
    let long: Vec<String> = (0..30).map(|n| format!("line {n}.")).collect();
    Viewer::new(vec![
        ("a.toml".to_owned(), Text::from(long.join("\n"))),
        ("b.toml".to_owned(), Text::from("second file")),
    ])
}

#[test]
fn a_patch_is_split_into_its_files() {
    // The second file's text holds a line that looks like a header.
    let one = "diff --git project/a b updated/a b\n--- project/a b\n+++ updated/a b\n@@ -1 +1 @@\n-x\n+y\n";
    let two = "diff --git rust/m.toml project/m.toml\n@@ -1 +1 @@\n-x\n+diff --git a/x b/x\n";
    assert_eq!(
        files(&format!("{one}{two}")),
        [("a b".to_owned(), one), ("rust/m.toml".to_owned(), two)]
    );
    assert!(files("").is_empty());
}

#[test]
fn keys_move_between_files_and_stop_at_the_ends() {
    let mut v = viewer();
    assert!(screen(&v).contains("line 0."));
    press(&mut v, KeyCode::Char('n'));
    press(&mut v, KeyCode::Char('n'));
    let shown = screen(&v);
    assert!(
        shown.contains("second file") && shown.contains("2 of 2"),
        "{shown}"
    );
    press(&mut v, KeyCode::Char('p'));
    press(&mut v, KeyCode::Char('p'));
    assert!(screen(&v).contains("line 0."));
}

#[test]
fn scrolling_stops_with_the_last_line_at_the_bottom() {
    let mut v = viewer();
    screen(&v);
    press(&mut v, KeyCode::PageDown);
    let shown = screen(&v);
    assert!(
        shown.contains("line 10.") && !shown.contains("line 9."),
        "{shown}"
    );
    for _ in 0..50 {
        press(&mut v, KeyCode::Down);
    }
    let shown = screen(&v);
    assert!(
        shown.contains("line 20.") && shown.contains("line 29."),
        "{shown}"
    );
    press(&mut v, KeyCode::Up);
    assert!(screen(&v).contains("line 19."));
    // Another file starts at its top.
    press(&mut v, KeyCode::Char('n'));
    press(&mut v, KeyCode::Char('p'));
    assert!(screen(&v).contains("line 0."));
}

#[test]
fn q_esc_and_ctrl_c_close_it() {
    let mut v = viewer();
    assert!(press(&mut v, KeyCode::Char('q')).is_some());
    assert!(press(&mut v, KeyCode::Esc).is_some());
    let ctrl_c = KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL);
    assert!(v.key(ctrl_c).is_some());
    let release = KeyEvent::new_with_kind(KeyCode::Esc, KeyModifiers::NONE, KeyEventKind::Release);
    assert!(v.key(release).is_none());
}
