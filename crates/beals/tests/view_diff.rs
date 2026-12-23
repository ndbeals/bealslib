use beals::tui::diff::{Shape, Viewer, files};
use ratatui::Terminal;
use ratatui::backend::TestBackend;
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use ratatui::text::Text;

const SIDES: (&str, &str) = ("yours now", "after the update");

fn press(v: &mut Viewer, code: KeyCode) -> Option<()> {
    v.key(KeyEvent::new(code, KeyModifiers::NONE))
}

fn screen(v: &Viewer) -> String {
    sized(v, 60)
}

fn sized(v: &Viewer, width: u16) -> String {
    let mut terminal = Terminal::new(TestBackend::new(width, 14)).unwrap();
    terminal.draw(|frame| v.render(frame)).unwrap();
    let buffer = terminal.backend().buffer();
    let row = |y| {
        (0..width)
            .map(|x| buffer[(x, y)].symbol())
            .collect::<String>()
    };
    (0..14).map(row).collect::<Vec<_>>().join("\n")
}

fn viewer() -> Viewer {
    let long: Vec<String> = (0..30).map(|n| format!("line {n}.")).collect();
    let files = vec![
        ("a.toml".to_owned(), long.join("\n")),
        ("b.toml".to_owned(), "second file".to_owned()),
    ];
    Viewer::new(files, |patch, _| Ok(Text::from(patch.to_owned())), SIDES)
}

#[test]
fn a_line_above_names_the_sides_also_when_scrolled() {
    let mut v = viewer();
    let legend = "- yours now   + after the update";
    assert!(screen(&v).starts_with(legend));
    press(&mut v, KeyCode::End);
    assert!(screen(&v).starts_with(legend));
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

#[test]
fn the_diff_is_laid_out_for_the_pane_again_when_it_or_the_layout_changes() {
    let show = |_: &str, shape: Shape| Ok(Text::from(format!("{shape:?}")));
    let mut v = Viewer::new(vec![("a".to_owned(), String::new())], show, SIDES);
    // The list takes 12 columns and the pane's border 2.
    assert!(sized(&v, 100).contains("width: 86, side_by_side: false"));
    assert!(sized(&v, 80).contains("width: 66, side_by_side: false"));
    press(&mut v, KeyCode::Char('s'));
    assert!(sized(&v, 80).contains("width: 66, side_by_side: true"));
}

#[test]
fn a_failing_delta_shows_its_error() {
    let v = Viewer::new(
        vec![("a".to_owned(), String::new())],
        |_, _| anyhow::bail!("delta failed"),
        SIDES,
    );
    assert!(screen(&v).contains("delta failed"));
}
