use std::collections::BTreeMap;
use std::path::Path;

use anyhow::{Result, bail};
use beals::engine::{AllDecisions, Engine, Proposed, TemplateConflict};
use beals::flow::{self, Ask, Filled, Head, Offer, Questions, Review, Section, Typed, Verdict};
use beals::merge::Note;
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

/// A form starting from the template's defaults overlaid by `set`, as `apply` does.
fn form<'a>(t: &'a Template, set: &str) -> Form<'a> {
    Form::new(questions(t, set)).unwrap()
}

fn questions<'a>(t: &'a Template, set: &str) -> Questions<'a> {
    from(t, set, BTreeMap::new())
}

/// As [`questions`], with where values are from.
fn from<'a>(t: &'a Template, set: &str, origins: BTreeMap<String, String>) -> Questions<'a> {
    let mut values = defaults(&t.vars, Path::new(".")).unwrap();
    values.extend(set.parse::<toml::Table>().unwrap());
    let start = Proposed { values, origins };
    Questions {
        head: Head {
            command: "apply",
            ..Head::default()
        },
        sections: vec![Section {
            title: "t",
            about: "",
            vars: &t.vars,
            hidden: Vec::new(),
        }],
        starts: Box::new(move |_, _| start.clone()),
        typed: Typed::new(),
        refused: None,
        dir: Path::new("."),
    }
}

/// Ctrl-N, which finishes a form from any variable.
fn finish(form: &mut Form) -> Option<FormOutcome> {
    ctrl(form, 'n')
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
    sized(form, 100, 30)
}

fn sized(form: &Form, width: u16, height: u16) -> String {
    let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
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
        Some(FormOutcome::Done(mut answers, _)) => answers.remove(0).1,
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
    assert!(finish(&mut f).is_none(), "an invalid form must not finish");
    clear(&mut f);
    type_text(&mut f, "0");
    assert!(screen(&f).contains("minimum"), "{}", screen(&f));
    clear(&mut f);
    type_text(&mut f, "7");
    assert!(!screen(&f).contains("expected a whole number"));
    assert_eq!(done(finish(&mut f))["count"], 7.into());
}

#[test]
fn integer_edge_inputs_never_store() {
    let t = template(MANIFEST);
    for input in ["", "-", "99999999999999999999", "1.5", " "] {
        let mut f = form(&t, "");
        goto(&mut f, "count");
        clear(&mut f);
        type_text(&mut f, input);
        assert!(finish(&mut f).is_none(), "{input:?}");
        assert_eq!(f.selected(), Some("count"), "{input:?}");
    }
}

#[test]
fn bool_toggle_and_enter_done() {
    let t = template(MANIFEST);
    let mut f = form(&t, "");
    assert_eq!(f.selected(), Some("gui"));
    assert!(press(&mut f, KeyCode::Char(' ')).is_none());
    let values = done(finish(&mut f));
    assert_eq!(values["gui"], true.into());
    assert_eq!(values["count"], 3.into());
    assert_eq!(values["edition"], "2024".into());
}

#[test]
fn a_choice_changes_with_space_and_the_arrows_beside_it() {
    let t = template(MANIFEST);
    let mut f = form(&t, "");
    goto(&mut f, "edition");
    press(&mut f, KeyCode::Left);
    assert!(screen(&f).contains("(x) 2021"), "{}", screen(&f));
    assert_eq!(f.selected(), Some("edition"));
    press(&mut f, KeyCode::Char(' '));
    press(&mut f, KeyCode::Right);
    assert_eq!(done(finish(&mut f))["edition"], "2021".into());
}

#[test]
fn moving_past_a_choice_does_not_change_it() {
    let t = template(MANIFEST);
    let mut f = form(&t, "");
    let codes = [KeyCode::Down, KeyCode::Down, KeyCode::Down, KeyCode::Up];
    for (code, on) in codes
        .into_iter()
        .zip(["count", "edition", "name", "edition"])
    {
        press(&mut f, code);
        assert_eq!(f.selected(), Some(on));
    }
    press(&mut f, KeyCode::Tab);
    assert_eq!(done(finish(&mut f))["edition"], "2024".into());
}

#[test]
fn a_variable_that_does_not_apply_says_why_and_cannot_be_selected() {
    let t = template(
        "[vars]\nlicense = false\n[vars.holder]\ntype = \"string\"\nminLength = 1\ndefault = \"x\"\nwhen = \"license\"\n",
    );
    let mut f = form(&t, "");
    assert!(
        screen(&f).contains("- holder   needs license"),
        "{}",
        screen(&f)
    );
    press(&mut f, KeyCode::Down);
    assert_eq!(f.selected(), Some("license"));
    // Even an empty value would not stop the form, and it keeps its default.
    assert_eq!(done(finish(&mut f))["holder"], "x".into());
    press(&mut f, KeyCode::Char(' '));
    assert!(!screen(&f).contains("needs license"), "{}", screen(&f));
    press(&mut f, KeyCode::Down);
    assert_eq!(f.selected(), Some("holder"));
}

#[test]
fn hidden_invalid_variable_does_not_block() {
    let t = template(
        "[vars]\nlicense = false\n[vars.holder]\ntype = \"string\"\nminLength = 1\nwhen = \"license\"\n",
    );
    let mut f = form(&t, "");
    assert!(matches!(finish(&mut f), Some(FormOutcome::Done(..))));
    let mut f = form(&t, "license = true");
    assert!(finish(&mut f).is_none());
    assert_eq!(f.selected(), Some("holder"));
}

#[test]
fn ctrl_r_resets_to_default() {
    let t = template(MANIFEST);
    let mut f = form(&t, "");
    goto(&mut f, "name");
    type_text(&mut f, "1");
    assert!(finish(&mut f).is_none(), "digits break the pattern");
    assert!(ctrl(&mut f, 'r').is_none());
    assert_eq!(done(finish(&mut f))["name"], "abc".into());
}

#[test]
fn esc_asks_before_it_quits_and_ctrl_c_does_not() {
    let t = template(MANIFEST);
    let mut f = form(&t, "");
    assert!(press(&mut f, KeyCode::Esc).is_none());
    assert!(screen(&f).contains("Quit?"), "{}", screen(&f));
    // Any key but y stays, and does nothing else.
    assert!(press(&mut f, KeyCode::Down).is_none());
    assert!(!screen(&f).contains("Quit?"), "{}", screen(&f));
    assert_eq!(f.selected(), Some("gui"));
    press(&mut f, KeyCode::Esc);
    let quit = press(&mut f, KeyCode::Char('y'));
    assert!(matches!(quit, Some(FormOutcome::Cancelled)));
    let quit = ctrl(&mut form(&t, ""), 'c');
    assert!(matches!(quit, Some(FormOutcome::Cancelled)));
}

fn one_section<const N: usize>(typed: [(String, String); N]) -> Typed {
    Typed::from([("t".to_owned(), BTreeMap::from(typed))])
}

#[test]
fn what_was_typed_is_there_again_after_going_back() {
    let t = template(MANIFEST);
    let mut q = questions(&t, "");
    q.head.back = true;
    let mut f = Form::new(q).unwrap();
    goto(&mut f, "count");
    clear(&mut f);
    type_text(&mut f, "x");
    goto(&mut f, "name");
    type_text(&mut f, "d");
    // Also what is not valid; only what was edited, so the rest can follow other answers.
    let Some(FormOutcome::Back(typed)) = press(&mut f, KeyCode::Esc) else {
        panic!("back")
    };
    let expected = [("count", "x"), ("name", "abcd")];
    let expected = expected.map(|(name, text)| (name.to_owned(), text.to_owned()));
    assert_eq!(typed, one_section(expected));

    let mut q = questions(&t, "gui = true\nname = \"other\"");
    q.typed = typed;
    let mut f = Form::new(q).unwrap();
    assert_eq!(f.selected(), Some("gui"));
    assert!(finish(&mut f).is_none());
    assert_eq!(f.selected(), Some("count"));
    clear(&mut f);
    type_text(&mut f, "5");
    let values = done(finish(&mut f));
    assert_eq!(values["name"], "abcd".into());
    assert_eq!(values["gui"], true.into());
}

#[test]
fn a_value_from_elsewhere_says_so_until_it_is_changed() {
    let t = template(MANIFEST);
    let origins = BTreeMap::from([("gui".to_owned(), "rust".to_owned())]);
    let q = from(&t, "gui = true", origins);
    let mut f = Form::new(q).unwrap();
    assert!(screen(&f).contains("yes, from rust"), "{}", screen(&f));
    // The default is then a choice too, and stays one.
    ctrl(&mut f, 'r');
    assert!(!screen(&f).contains("from rust"), "{}", screen(&f));
    let Some(FormOutcome::Done(answers, typed)) = finish(&mut f) else {
        panic!("done")
    };
    assert_eq!(answers[0].1["gui"], false.into());
    assert_eq!(typed["t"]["gui"], "false");
}

#[test]
fn a_refused_value_blocks_until_it_is_edited() {
    let t = template(MANIFEST);
    let mut q = questions(&t, "");
    q.refused = Some(("name".to_owned(), "is taken".to_owned()));
    let mut f = Form::new(q).unwrap();
    assert!(finish(&mut f).is_none());
    assert_eq!(f.selected(), Some("name"));
    assert!(screen(&f).contains("! name is taken"), "{}", screen(&f));
    type_text(&mut f, "x");
    assert_eq!(done(finish(&mut f))["name"], "abcx".into());
}

#[test]
fn enter_goes_through_the_variables_and_stops_at_a_wrong_one() {
    let t = template(MANIFEST);
    let mut f = form(&t, "count = 0");
    let enter = KeyCode::Enter;
    assert!(press(&mut f, enter).is_none());
    assert!(press(&mut f, enter).is_none());
    assert_eq!(f.selected(), Some("count"));
    clear(&mut f);
    type_text(&mut f, "2");
    for on in ["edition", "name"] {
        assert!(press(&mut f, enter).is_none());
        assert_eq!(f.selected(), Some(on));
    }
    assert_eq!(done(press(&mut f, enter))["count"], 2.into());
}

#[test]
fn ctrl_w_deletes_a_word_and_ctrl_u_all_before_the_cursor() {
    let t = template("[vars.t]\ntype = \"string\"\ndefault = \"one, two  \"\n");
    let mut f = form(&t, "");
    ctrl(&mut f, 'w');
    type_text(&mut f, "x");
    assert!(screen(&f).contains("> one, x"), "{}", screen(&f));
    press(&mut f, KeyCode::Left);
    ctrl(&mut f, 'u');
    assert_eq!(done(finish(&mut f))["t"], "x".into());
}

#[test]
fn the_end_of_a_long_text_shows_with_the_cursor_in_the_box() {
    let t = template("[vars.t]\ntype = \"string\"\ndefault = \"\"\n");
    let mut f = form(&t, "");
    type_text(&mut f, &"a".repeat(90));
    type_text(&mut f, "end");
    assert!(screen(&f).contains("aend"), "{}", screen(&f));
    assert!(cursor_x(&f) < 99, "{}", cursor_x(&f));
    press(&mut f, KeyCode::Home);
    assert!(screen(&f).contains("> aaa"), "{}", screen(&f));
}

#[test]
fn a_tiny_terminal_shows_the_selected_value_and_what_is_wrong() {
    let t = template(MANIFEST);
    let mut f = form(&t, "");
    goto(&mut f, "edition");
    assert!(
        sized(&f, 44, 8).contains("(x) 2024"),
        "{}",
        sized(&f, 44, 8)
    );
    goto(&mut f, "count");
    clear(&mut f);
    let shown = sized(&f, 44, 8);
    assert!(shown.contains("! count expected a whole"), "{shown}");
    assert!(
        shown.contains("Enter next") && shown.contains("Esc quit"),
        "{shown}"
    );
    // No size may panic.
    for (width, height) in [(1, 1), (5, 3), (20, 5), (60, 14), (250, 80)] {
        sized(&f, width, height);
    }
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
    let values = done(finish(&mut f));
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
    assert!(finish(&mut f).is_none());
    assert_eq!(f.selected(), Some("count"));
    clear(&mut f);
    type_text(&mut f, "2");
    assert!(finish(&mut f).is_none());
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
    assert_eq!(done(finish(&mut f))["name"], "ac".into());
}

#[test]
fn a_required_variable_without_a_value_blocks_and_shows_why() {
    let t = template("[vars.who]\ntype = \"string\"\nminLength = 1\n");
    let mut f = form(&t, "");
    assert!(screen(&f).contains("is required"), "{}", screen(&f));
    assert!(finish(&mut f).is_none());
    type_text(&mut f, "me");
    assert_eq!(done(finish(&mut f))["who"], "me".into());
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
    assert_eq!(done(finish(&mut f))["t"], "x@".into());
    // Ctrl or Alt alone are shortcuts, not text.
    let mut f = form(&t, "");
    f.key(KeyEvent::new(KeyCode::Char('q'), KeyModifiers::CONTROL));
    f.key(KeyEvent::new(KeyCode::Char('q'), KeyModifiers::ALT));
    assert_eq!(done(finish(&mut f))["t"], "x".into());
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
    assert_eq!(done(finish(&mut f))["t"], "abcd".into());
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
fn a_condition_that_fails_shows_the_variable_and_why() {
    let t = template(
        "[vars.count]\ntype = \"integer\"\ndefault = 0\n[vars.extra]\ntype = \"string\"\ndefault = \"d\"\nwhen = \"count + 1 > 2\"\n",
    );
    let mut f = form(&t, "");
    assert!(screen(&f).contains("- extra"), "{}", screen(&f));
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
    assert!(
        screen(&f).contains("- how    needs names"),
        "{}",
        screen(&f)
    );
    type_text(&mut f, "ab, c");
    assert!(screen(&f).contains("names  ab, c"), "{}", screen(&f));
    assert!(screen(&f).contains("how    d"), "{}", screen(&f));
    let Some(FormOutcome::Done(answers, _)) = finish(&mut f) else {
        panic!("done")
    };
    assert_eq!(answers[0].1["names"], toml::Value::from(vec!["ab", "c"]));

    // An invalid stored value that is left out neither shows nor blocks.
    let mut q = questions(&t, "names = [\"1\"]");
    q.sections[0].hidden = vec!["names".into()];
    let mut f = Form::new(q).unwrap();
    assert!(!screen(&f).contains("names  "), "{}", screen(&f));
    let Some(FormOutcome::Done(answers, _)) = finish(&mut f) else {
        panic!("done")
    };
    assert_eq!(answers[0].1["names"], toml::Value::from(vec!["1"]));
}

#[test]
fn a_screen_without_a_terminal_is_an_error_not_a_hang() {
    if beals::tui::terminal::is_interactive() {
        return; // a person running the tests at a terminal: do not open a screen
    }
    let err = beals::tui::terminal::run(&mut (), |(), _| Some(()), |(), _| {}).unwrap_err();
    assert!(format!("{err:#}").contains("terminal"), "{err:#}");
}

/// Runs `apply` until the form for the variables, which it shows to the function.
struct Watch<'a>(&'a dyn Fn(Form));

impl Ask for Watch<'_> {
    fn pick(&self, _: &Head, _: &[Offer], _: &[String]) -> Result<Vec<String>> {
        bail!("not asked")
    }

    fn fill(&self, q: Questions) -> Result<Filled> {
        let is_name = q.sections[0].title == "project";
        let mut form = Form::new(q)?;
        if is_name && let Some(FormOutcome::Done(answers, typed)) = finish(&mut form) {
            return Ok(Filled::Next(answers, typed));
        }
        (self.0)(form);
        bail!("seen")
    }

    fn confirm(&self, _: &Review) -> Result<Verdict> {
        bail!("not asked")
    }

    fn decide(&self, _: &[TemplateConflict], _: &[Note], _: usize) -> Result<AllDecisions> {
        bail!("not asked")
    }
}

/// The form of `apply a,none,c,d`, whose templates share `v`.
fn tree(watch: &dyn Fn(Form)) {
    let template = |name, vars: &str| Template::new(name, &format!("[vars]\n{vars}"), &[]).unwrap();
    let templates = [
        template("a", "on = true\nv = \"x\"\n"),
        template("none", ""),
        template("c", "v = \"y\"\nu = \"u\"\n"),
        template("d", "v = \"x\"\nn = 1\n"),
    ];
    let engine = Engine {
        templates: &templates,
        version: "0.1.0",
    };
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path().join("app");
    let ask = Watch(watch);
    let list = Some("a,none,c,d");
    let done = flow::apply(
        &engine,
        list,
        Some(dir),
        temp.path(),
        &[],
        Some(&ask),
        false,
    );
    assert_eq!(done.unwrap_err().to_string(), "seen");
}

/// The lines of the list on the left, without the box and the spaces between words.
fn list(form: &Form) -> Vec<String> {
    let shown = screen(form);
    let lines = shown.lines().skip_while(|line| !line.starts_with('┌'));
    let lines = lines.skip(1).take_while(|line| !line.starts_with('└'));
    let words = lines.map(|line| {
        let left = line.trim_start_matches('│').split('│').next().unwrap();
        left.split_whitespace().collect::<Vec<_>>().join(" ")
    });
    words.filter(|line| !line.is_empty()).collect()
}

#[test]
fn several_templates_are_a_tree_that_shows_which_value_fills_which() {
    tree(&|mut f| {
        assert_eq!(
            list(&f),
            [
                "▾ a",
                "> ├ on yes",
                "└ > v x fills 2 others",
                "none nothing to set",
                "▾ c",
                "├ < v x from a",
                "└ u u",
                "▾ d",
                // Its default too, and not from `c`, which only passed it on.
                "├ < v x from a",
                "└ n 1",
            ]
        );
        press(&mut f, KeyCode::Down);
        type_text(&mut f, "z");
        let shown = list(&f);
        assert_eq!(shown[2], "> └ * v xz fills 2 others");
        assert_eq!(
            [&shown[5], &shown[8]],
            ["├ < v xz from a", "├ < v xz from a"]
        );
        assert!(screen(&f).contains("Fills    c, d"), "{}", screen(&f));

        // One changed on its own no longer follows, and fills those after it.
        press(&mut f, KeyCode::Enter);
        type_text(&mut f, "1");
        let shown = list(&f);
        assert_eq!(shown[2], "└ * v xz changed");
        assert_eq!(shown[5], "> ├ * v xz1 fills d");
        assert_eq!(shown[8], "├ < v xz1 from c");
        // Back to what it was, it follows again.
        press(&mut f, KeyCode::Backspace);
        assert_eq!(list(&f)[8], "├ < v xz from a");
        assert!(screen(&f).contains("Now      xz, from a"), "{}", screen(&f));

        let Some(FormOutcome::Done(answers, typed)) = finish(&mut f) else {
            panic!("done")
        };
        let v = answers.iter().filter_map(|(_, values)| values.get("v"));
        assert_eq!(v.collect::<Vec<_>>(), [&"xz".into(); 3]);
        assert_eq!(typed["a"]["v"], "xz");
        assert!(typed["c"].is_empty() && typed["d"].is_empty());
    });
}

#[test]
fn a_tree_that_does_not_fit_shows_the_template_of_the_selected_variable() {
    tree(&|mut f| {
        for _ in 0..4 {
            press(&mut f, KeyCode::Enter);
        }
        let shown = sized(&f, 44, 6);
        assert!(
            shown.contains("  ▾ d ") && shown.contains("> ├ < v"),
            "{shown}"
        );
        for (width, height) in [(1, 1), (5, 3), (20, 5), (60, 14), (250, 80)] {
            sized(&f, width, height);
        }
    });
}

#[test]
fn a_template_folds_and_page_keys_go_from_one_to_the_next() {
    tree(&|mut f| {
        // To its own name first; `none` has nothing to select.
        press(&mut f, KeyCode::PageUp);
        assert_eq!((f.selected(), &*list(&f)[0]), (None, "> ▾ a"));
        press(&mut f, KeyCode::PageUp);
        assert_eq!(list(&f)[0], "> ▾ a");
        press(&mut f, KeyCode::PageDown);
        assert_eq!(list(&f)[4], "> ▾ c");
        assert!(screen(&f).contains("Space fold"), "{}", screen(&f));

        press(&mut f, KeyCode::Char(' '));
        let shown = list(&f);
        assert_eq!(shown[4..6], ["> ▸ c 2 settings", "▾ d"]);
        assert!(screen(&f).contains("Space unfold"), "{}", screen(&f));
        // What is folded still counts, and Enter passes it.
        assert!(screen(&f).contains("6 settings"), "{}", screen(&f));
        press(&mut f, KeyCode::Enter);
        assert_eq!(list(&f)[6], "> ├ < v x from a");

        press(&mut f, KeyCode::PageUp);
        press(&mut f, KeyCode::Left);
        assert_eq!(list(&f)[5], "> ▸ d 2 settings");
        press(&mut f, KeyCode::PageUp);
        press(&mut f, KeyCode::Right);
        assert_eq!(list(&f)[4..6], ["> ▾ c", "├ < v x from a"]);
        for (width, height) in [(1, 1), (5, 3), (20, 5), (60, 14), (250, 80)] {
            sized(&f, width, height);
        }
        assert!(finish(&mut f).is_some());
    });
}

#[test]
fn a_folded_template_with_a_wrong_value_unfolds_to_show_it() {
    tree(&|mut f| {
        press(&mut f, KeyCode::PageDown);
        press(&mut f, KeyCode::PageDown);
        press(&mut f, KeyCode::Enter);
        press(&mut f, KeyCode::Down);
        assert_eq!(f.selected(), Some("n"));
        clear(&mut f);
        press(&mut f, KeyCode::PageUp);
        press(&mut f, KeyCode::Char(' '));
        assert_eq!(list(&f).last().unwrap(), "> ▸ d 2 settings, 1 to fill in");
        // Nothing after it to go to, so this would finish.
        assert!(press(&mut f, KeyCode::Enter).is_none());
        assert_eq!(f.selected(), Some("n"));
        assert_eq!(list(&f).last().unwrap(), "> └ ! n (needs a value)");
    });
}
