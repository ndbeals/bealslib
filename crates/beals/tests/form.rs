use std::path::Path;

use beals::template::Template;
use beals::tui::form::{Form, FormOutcome};
use beals::tui::terminal::{burst_keys, paste_keys};
use beals::vars::defaults;
use ratatui::Terminal;
use ratatui::backend::TestBackend;
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers};

const MANIFEST: &str = "
[vars.gui]
type = \"boolean\"
description = \"Uses GPUI\"
default = false

[vars.count]
type = \"integer\"
description = \"How many\"
minimum = 1
default = 3

[vars.edition]
type = \"string\"
description = \"Rust edition\"
enum = [\"2021\", \"2024\"]
default = \"2024\"

[vars.name]
type = \"string\"
description = \"Project name\"
pattern = \"^[a-z]+$\"
default = \"abc\"
";

fn template(manifest: &str) -> Template {
    Template::new("t", manifest, &[]).unwrap()
}

/// A form starting from the template's defaults overlaid by `set`, like `Engine::proposed_vars`.
fn form<'a>(t: &'a Template, set: &str) -> Form<'a> {
    let mut values = defaults(&t.vars, Path::new(".")).unwrap();
    values.extend(set.parse::<toml::Table>().unwrap());
    Form::new("t", &t.vars, values, Path::new(".")).unwrap()
}

fn press(form: &mut Form, code: KeyCode) -> Option<FormOutcome> {
    form.key(KeyEvent::new(code, KeyModifiers::NONE))
}

fn ctrl(form: &mut Form, c: char) -> Option<FormOutcome> {
    form.key(KeyEvent::new(KeyCode::Char(c), KeyModifiers::CONTROL))
}

fn type_text(form: &mut Form, text: &str) {
    for c in text.chars() {
        assert!(press(form, KeyCode::Char(c)).is_none());
    }
}

fn clear(form: &mut Form) {
    press(form, KeyCode::End);
    for _ in 0..40 {
        press(form, KeyCode::Backspace);
    }
}

fn goto(form: &mut Form, name: &str) {
    for _ in 0..10 {
        if form.selected() == Some(name) {
            return;
        }
        press(form, KeyCode::Tab);
    }
    panic!("no variable {name}");
}

fn screen(form: &Form) -> String {
    let mut terminal = Terminal::new(TestBackend::new(100, 30)).unwrap();
    terminal.draw(|frame| form.render(frame)).unwrap();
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

fn done(outcome: Option<FormOutcome>) -> toml::Table {
    match outcome {
        Some(FormOutcome::Done(values)) => values,
        _ => panic!("expected Done"),
    }
}

#[test]
fn text_edit_validates_live() {
    let t = template(MANIFEST);
    let mut f = form(&t, "");
    goto(&mut f, "count");
    clear(&mut f);
    type_text(&mut f, "abc");
    assert!(
        screen(&f).contains("expected a whole number"),
        "{}",
        screen(&f)
    );
    assert!(
        press(&mut f, KeyCode::Enter).is_none(),
        "an invalid form must not finish"
    );
    clear(&mut f);
    type_text(&mut f, "0");
    assert!(screen(&f).contains("minimum"), "{}", screen(&f));
    clear(&mut f);
    type_text(&mut f, "7");
    assert!(!screen(&f).contains("expected a whole number"));
    assert_eq!(done(press(&mut f, KeyCode::Enter))["count"], 7.into());
}

#[test]
fn integer_edge_inputs_never_store() {
    let t = template(MANIFEST);
    for input in ["", "-", "99999999999999999999", "1.5", " "] {
        let mut f = form(&t, "");
        goto(&mut f, "count");
        clear(&mut f);
        type_text(&mut f, input);
        assert!(press(&mut f, KeyCode::Enter).is_none(), "{input:?}");
        assert_eq!(f.selected(), Some("count"), "{input:?}");
    }
}

#[test]
fn bool_toggle_and_enter_done() {
    let t = template(MANIFEST);
    let mut f = form(&t, "");
    assert_eq!(f.selected(), Some("gui"));
    assert!(press(&mut f, KeyCode::Char(' ')).is_none());
    let values = done(press(&mut f, KeyCode::Enter));
    assert_eq!(values["gui"], true.into());
    assert_eq!(values["count"], 3.into());
    assert_eq!(values["edition"], "2024".into());
}

#[test]
fn enum_picker_selects() {
    let t = template(MANIFEST);
    let mut f = form(&t, "");
    goto(&mut f, "edition");
    // Up and Down move the highlight inside a picker, not between variables.
    press(&mut f, KeyCode::Up);
    assert_eq!(f.selected(), Some("edition"));
    // Highlighting is not choosing: Enter selects, a second Enter finishes.
    assert!(press(&mut f, KeyCode::Enter).is_none());
    assert_eq!(
        done(press(&mut f, KeyCode::Enter))["edition"],
        "2021".into()
    );
}

#[test]
fn when_hides_holder() {
    let t = template(
        "[vars]\nlicense = false\n[vars.holder]\ntype = \"string\"\nminLength = 1\ndefault = \"x\"\nwhen = \"license\"\n",
    );
    let mut f = form(&t, "");
    assert!(!screen(&f).contains("holder"), "{}", screen(&f));
    // Hidden: even an empty value would not stop the form, and it keeps its default.
    assert_eq!(done(press(&mut f, KeyCode::Enter))["holder"], "x".into());
    let mut f = form(&t, "");
    press(&mut f, KeyCode::Char(' '));
    assert!(screen(&f).contains("holder"), "{}", screen(&f));
}

#[test]
fn hidden_invalid_variable_does_not_block() {
    let t = template(
        "[vars]\nlicense = false\n[vars.holder]\ntype = \"string\"\nminLength = 1\nwhen = \"license\"\n",
    );
    let mut f = form(&t, "");
    assert!(matches!(
        press(&mut f, KeyCode::Enter),
        Some(FormOutcome::Done(_))
    ));
    let mut f = form(&t, "license = true");
    assert!(press(&mut f, KeyCode::Enter).is_none());
    assert_eq!(f.selected(), Some("holder"));
}

#[test]
fn ctrl_r_resets_to_default() {
    let t = template(MANIFEST);
    let mut f = form(&t, "");
    goto(&mut f, "name");
    type_text(&mut f, "1");
    assert!(
        press(&mut f, KeyCode::Enter).is_none(),
        "digits break the pattern"
    );
    assert!(ctrl(&mut f, 'r').is_none());
    assert_eq!(done(press(&mut f, KeyCode::Enter))["name"], "abc".into());
}

#[test]
fn esc_and_ctrl_c_cancel() {
    let t = template(MANIFEST);
    assert!(matches!(
        press(&mut form(&t, ""), KeyCode::Esc),
        Some(FormOutcome::Cancelled)
    ));
    assert!(matches!(
        ctrl(&mut form(&t, ""), 'c'),
        Some(FormOutcome::Cancelled)
    ));
}

#[test]
fn release_and_repeat_events_are_ignored() {
    let t = template(MANIFEST);
    let mut f = form(&t, "");
    for kind in [KeyEventKind::Release, KeyEventKind::Repeat] {
        let event = |code| KeyEvent::new_with_kind(code, KeyModifiers::NONE, kind);
        assert!(f.key(event(KeyCode::Down)).is_none());
        assert!(f.key(event(KeyCode::Tab)).is_none());
        assert!(f.key(event(KeyCode::Char(' '))).is_none());
        assert!(f.key(event(KeyCode::Esc)).is_none());
        assert_eq!(f.selected(), Some("gui"), "{kind:?}");
    }
    goto(&mut f, "name");
    for kind in [KeyEventKind::Release, KeyEventKind::Repeat] {
        f.key(KeyEvent::new_with_kind(
            KeyCode::Char('z'),
            KeyModifiers::NONE,
            kind,
        ));
        f.key(KeyEvent::new_with_kind(
            KeyCode::Backspace,
            KeyModifiers::NONE,
            kind,
        ));
    }
    let values = done(press(&mut f, KeyCode::Enter));
    assert_eq!(values["name"], "abc".into());
    assert_eq!(values["gui"], false.into());
    // A press moves once.
    let mut f = form(&t, "");
    press(&mut f, KeyCode::Down);
    assert_eq!(f.selected(), Some("count"));
}

#[test]
fn enter_on_invalid_jumps_to_first_invalid() {
    let t = template(MANIFEST);
    let mut f = form(&t, "count = 0\nname = \"BAD\"");
    assert_eq!(f.selected(), Some("gui"));
    assert!(press(&mut f, KeyCode::Enter).is_none());
    assert_eq!(f.selected(), Some("count"));
    clear(&mut f);
    type_text(&mut f, "2");
    assert!(press(&mut f, KeyCode::Enter).is_none());
    assert_eq!(f.selected(), Some("name"));
}

#[test]
fn text_editing_moves_the_cursor() {
    let t = template(MANIFEST);
    let mut f = form(&t, "");
    goto(&mut f, "name");
    press(&mut f, KeyCode::Home);
    type_text(&mut f, "x");
    // "xabc" with the cursor after x: Right passes a, Delete removes b, Left goes back to after x.
    press(&mut f, KeyCode::Right);
    press(&mut f, KeyCode::Delete);
    press(&mut f, KeyCode::Left);
    press(&mut f, KeyCode::Backspace);
    assert_eq!(done(press(&mut f, KeyCode::Enter))["name"], "ac".into());
}

#[test]
fn a_required_variable_without_a_value_blocks_and_shows_why() {
    let t = template("[vars.who]\ntype = \"string\"\nminLength = 1\n");
    let mut f = form(&t, "");
    assert!(screen(&f).contains("is required"), "{}", screen(&f));
    assert!(press(&mut f, KeyCode::Enter).is_none());
    type_text(&mut f, "me");
    assert_eq!(done(press(&mut f, KeyCode::Enter))["who"], "me".into());
}

#[test]
fn altgr_characters_are_typed() {
    // Windows reports AltGr as Ctrl+Alt with the character it makes.
    let t = template("[vars.t]\ntype = \"string\"\ndefault = \"x\"\n");
    let mut f = form(&t, "");
    f.key(KeyEvent::new(
        KeyCode::Char('@'),
        KeyModifiers::CONTROL | KeyModifiers::ALT,
    ));
    assert_eq!(done(press(&mut f, KeyCode::Enter))["t"], "x@".into());
    // Ctrl or Alt alone are shortcuts, not text.
    let mut f = form(&t, "");
    f.key(KeyEvent::new(KeyCode::Char('q'), KeyModifiers::CONTROL));
    f.key(KeyEvent::new(KeyCode::Char('q'), KeyModifiers::ALT));
    assert_eq!(done(press(&mut f, KeyCode::Enter))["t"], "x".into());
}

#[test]
fn leaving_a_picker_chooses_the_highlight_and_the_screen_says_how() {
    let t = template(MANIFEST);
    let mut f = form(&t, "");
    goto(&mut f, "edition");
    assert!(screen(&f).contains("Enter: choose"), "{}", screen(&f));
    press(&mut f, KeyCode::Up);
    press(&mut f, KeyCode::Tab);
    assert_eq!(
        done(press(&mut f, KeyCode::Enter))["edition"],
        "2021".into()
    );
}

#[test]
fn pasted_text_is_typed_and_its_newlines_never_confirm() {
    let t = template("[vars.t]\ntype = \"string\"\ndefault = \"\"\n");
    let mut f = form(&t, "");
    let keys = paste_keys("ab\r\ncd\n");
    assert_eq!(keys.len(), 4);
    for key in keys {
        assert!(f.key(key).is_none());
    }
    assert_eq!(done(press(&mut f, KeyCode::Enter))["t"], "abcd".into());
}

#[test]
fn a_burst_of_keys_is_a_paste_and_its_enters_are_dropped() {
    let key = |code| KeyEvent::new(code, KeyModifiers::NONE);
    let (a, enter) = (key(KeyCode::Char('a')), key(KeyCode::Enter));
    let mut released = a;
    released.kind = KeyEventKind::Release;
    assert_eq!(burst_keys(vec![a, released, enter, a]), [a, a]);
    // An Enter on its own, or after a key that types nothing, is meant.
    assert_eq!(burst_keys(vec![released, enter]), [enter]);
    let tab = key(KeyCode::Tab);
    assert_eq!(burst_keys(vec![tab, enter]), [tab, enter]);
}

/// Where the terminal cursor is after drawing the form.
fn cursor_x(form: &Form) -> u16 {
    let mut terminal = Terminal::new(TestBackend::new(100, 30)).unwrap();
    terminal.draw(|frame| form.render(frame)).unwrap();
    terminal.get_cursor_position().unwrap().x
}

#[test]
fn the_cursor_column_is_the_display_width_of_the_text_before_it() {
    let t = template("[vars.title]\ntype = \"string\"\ndefault = \"ab\"\n");
    let narrow = form(&t, "");
    let wide = form(&t, "title = \"\u{65e5}\u{672c}\"");
    // Two wide characters take four columns, two narrow ones two.
    assert_eq!(cursor_x(&wide), cursor_x(&narrow) + 2);
    // Moving left over one of them gives back two columns.
    let mut wide = wide;
    let end = cursor_x(&wide);
    press(&mut wide, KeyCode::Left);
    assert_eq!(cursor_x(&wide), end - 2);
}

#[test]
fn a_template_asking_again_after_another_undid_its_value_is_a_clash() {
    use beals::tui::check_clash;
    use beals::vars::Problem;
    let problem = |name: &str| Problem {
        name: name.to_owned(),
        message: "must be at most 3 characters".to_owned(),
    };
    let gave = |pairs: &[(&str, &str)]| -> Vec<(String, String)> {
        pairs
            .iter()
            .map(|(v, t)| ((*v).to_owned(), (*t).to_owned()))
            .collect()
    };
    // a answered x; b has a problem with it. That is b's question to ask: "abc" may fit both.
    check_clash(&gave(&[("x", "a")]), "b", &[problem("x")]).unwrap();
    // a asking again with nobody in between is no clash (as before).
    check_clash(&gave(&[("x", "a")]), "a", &[problem("x")]).unwrap();
    // Another variable is no clash.
    check_clash(&gave(&[("x", "a"), ("x", "b")]), "a", &[problem("y")]).unwrap();
    // a, b, then a again: they keep undoing each other.
    let e = check_clash(
        &gave(&[("x", "a"), ("x", "b")]),
        "a",
        &[problem("y"), problem("x")],
    )
    .unwrap_err()
    .to_string();
    assert!(
        e.contains("variable x") && e.contains('a') && e.contains(" b "),
        "{e}"
    );
    assert!(
        e.contains("keep undoing") && e.contains("must be at most 3 characters"),
        "{e}"
    );
    assert!(!e.contains("no one value"), "{e}");
}

#[test]
fn a_condition_that_fails_shows_the_variable_and_why() {
    let t = template(
        "[vars.count]\ntype = \"integer\"\ndefault = 0\n[vars.extra]\ntype = \"string\"\ndefault = \"d\"\nwhen = \"count + 1 > 2\"\n",
    );
    let mut f = form(&t, "");
    assert!(!screen(&f).contains("extra"), "{}", screen(&f));
    goto(&mut f, "count");
    clear(&mut f);
    goto(&mut f, "extra");
    assert!(
        screen(&f).contains("its condition failed"),
        "{}",
        screen(&f)
    );
}

#[test]
fn a_list_is_edited_as_text_and_shows_what_depends_on_it() {
    let t = template(
        "[vars.names]\ntype = \"array\"\ndefault = []\nitems.pattern = \"^[a-z]+$\"\n[vars.how]\ntype = \"string\"\ndefault = \"d\"\nwhen = \"names\"\n",
    );
    let mut f = form(&t, "");
    assert!(!screen(&f).contains("how = d"), "{}", screen(&f));
    type_text(&mut f, "ab, c");
    assert!(screen(&f).contains("names = ab, c"), "{}", screen(&f));
    assert!(screen(&f).contains("how = d"), "{}", screen(&f));
    let Some(FormOutcome::Done(values)) = press(&mut f, KeyCode::Enter) else {
        panic!("done")
    };
    assert_eq!(values["names"], toml::Value::from(vec!["ab", "c"]));

    // An invalid stored value that is left out neither shows nor blocks.
    let mut f = form(&t, "names = [\"1\"]").without(vec!["names".into()]);
    assert!(!screen(&f).contains("names"), "{}", screen(&f));
    let Some(FormOutcome::Done(values)) = press(&mut f, KeyCode::Enter) else {
        panic!("done")
    };
    assert_eq!(values["names"], toml::Value::from(vec!["1"]));
}
