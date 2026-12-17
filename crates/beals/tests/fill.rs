use std::path::Path;

use beals::template::Template;
use beals::tui::fill;

#[test]
fn a_template_without_variables_needs_no_form() {
    // No terminal here: asking would fail. There is nothing to ask.
    let t = Template::new("t", "[vars]\n", &[]).unwrap();
    let values = fill(&t, toml::Table::new(), Path::new(".")).unwrap();
    assert!(values.is_empty());
}

#[test]
fn only_what_was_asked_or_changed_goes_into_set() {
    use beals::vars::Problem;
    let asked: toml::Table = "needed = 1\nkept = 2\nedited = 3".parse().unwrap();
    // `needed` is asked for and comes back as it was: still part of the answer.
    let filled: toml::Table = "needed = 1\nkept = 2\nedited = 4".parse().unwrap();
    let problems = [Problem {
        name: "needed".into(),
        message: "is required".into(),
    }];
    let set = beals::tui::answers(&asked, &problems, filled);
    let mut names: Vec<&str> = set.keys().map(String::as_str).collect();
    names.sort_unstable();
    assert_eq!(names, ["edited", "needed"]);
}

#[test]
fn a_screen_without_a_terminal_is_an_error_not_a_hang() {
    if beals::tui::terminal::is_interactive() {
        return; // a person running the tests at a terminal: do not open a screen
    }
    let err = beals::tui::terminal::run(&mut (), |(), _| Some(()), |(), _| {}).unwrap_err();
    assert!(format!("{err:#}").contains("terminal"), "{err:#}");
}
