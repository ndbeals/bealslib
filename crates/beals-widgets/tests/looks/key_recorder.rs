//! The key recorder: what it takes from the app, and when it lets go.

use beals_widgets::{KeyRecorder, Style};
use gpui_kit::component::Theme;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{
    KeyBinding, KeyDownEvent, Keystroke, ParentElement, PlatformInput, Styled, TestAppContext,
    actions, div, point, px,
};

use super::{Bench, Log, open, pcpanel};

actions!(recorder_tests, [Undo]);

/// The recorder of an app whose Ctrl+Z and Escape do something. What happens is in the log.
fn bench(
    change: impl Fn(KeyRecorder) -> KeyRecorder + 'static,
    cx: &mut TestAppContext,
) -> (Bench, Log) {
    let log = Log::default();
    let (records, undoes) = (log.clone(), log.clone());
    cx.update(|cx| {
        cx.bind_keys([
            KeyBinding::new("ctrl-z", Undo, None),
            KeyBinding::new("escape", Undo, None),
        ]);
        cx.on_action(move |_: &Undo, _| undoes.borrow_mut().push("undo".into()));
    });
    let build = move || {
        let log = records.clone();
        let recorder = KeyRecorder::new("recorder").on_record(move |key, _, cx| {
            let os = cx.platform_info().os;
            log.borrow_mut().push(key.unparse(os));
        });
        div().w(px(300.)).child(change(recorder))
    };
    let bench = open(Style::plain(&Theme::default()), build, cx);
    let field = bench.field.clone();
    bench.update(cx, |window, cx| field.focus(window, cx));
    (bench, log)
}

fn click(bench: &Bench, cx: &mut TestAppContext) {
    bench.update(cx, |window, cx| window.click("recorder", cx));
}

fn is_recording(bench: &Bench, cx: &mut TestAppContext) -> bool {
    bench.update(cx, |window, _| {
        let label = window.find("recorder").label().map(str::to_owned);
        label.as_deref() == Some("Press the keys…")
    })
}

fn field_has_focus(bench: &Bench, cx: &mut TestAppContext) -> bool {
    bench.update(cx, |window, _| bench.field.is_focused(window))
}

fn took(log: &Log) -> Vec<String> {
    std::mem::take(&mut *log.borrow_mut())
}

#[gpui_kit::test]
fn it_takes_the_apps_shortcuts_only_while_it_records(cx: &mut TestAppContext) {
    let (bench, log) = bench(|recorder| recorder, cx);
    bench.press("ctrl-z", cx);
    assert_eq!(took(&log), ["undo"]);
    click(&bench, cx);
    assert!(is_recording(&bench, cx));
    bench.press("ctrl-z", cx);
    assert_eq!(took(&log), ["ctrl-z"]);
    assert!(!is_recording(&bench, cx));
    assert!(field_has_focus(&bench, cx), "as before the click");
    bench.press("ctrl-z", cx);
    assert_eq!(took(&log), ["undo"]);
}

#[gpui_kit::test]
fn a_key_that_is_held_on_does_not_reach_the_app(cx: &mut TestAppContext) {
    let (bench, log) = bench(|recorder| recorder, cx);
    for (key, want) in [("ctrl-z", &["ctrl-z"][..]), ("escape", &[])] {
        click(&bench, cx);
        bench.hold(key, cx);
        assert_eq!(took(&log), want, "{key}");
        assert!(field_has_focus(&bench, cx));
        bench.press(key, cx);
        assert_eq!(took(&log), ["undo"], "{key} works again");
    }
}

#[gpui_kit::test]
fn a_key_that_was_never_let_go_of_blocks_no_other(cx: &mut TestAppContext) {
    let (bench, log) = bench(|recorder| recorder, cx);
    click(&bench, cx);
    // As Win+D, whose end the window doesn't see.
    let down = KeyDownEvent {
        keystroke: Keystroke::parse("d").unwrap(),
        is_held: false,
        prefer_character_input: false,
    };
    bench.update(cx, |window, cx| {
        window.dispatch_event(PlatformInput::KeyDown(down), cx);
    });
    bench.press("ctrl-z", cx);
    assert_eq!(took(&log), ["d", "undo"]);
}

#[gpui_kit::test]
fn a_modifier_alone_waits_and_escape_ends_it(cx: &mut TestAppContext) {
    let (bench, log) = bench(|recorder| recorder, cx);
    click(&bench, cx);
    for key in ["shift", "control", "alt", "platform", "function"] {
        bench.press(key, cx);
        assert!(is_recording(&bench, cx), "{key}");
    }
    bench.press("escape", cx);
    assert!(!is_recording(&bench, cx));
    assert!(took(&log).is_empty());
    assert!(field_has_focus(&bench, cx));

    click(&bench, cx);
    bench.press("alt-escape", cx);
    assert_eq!(took(&log), ["alt-escape"]);
}

#[gpui_kit::test]
fn it_waits_on_after_a_key_that_is_not_accepted(cx: &mut TestAppContext) {
    let with_modifier = |key: &Keystroke| key.modifiers.modified();
    let (bench, log) = bench(move |recorder| recorder.accepts(with_modifier), cx);
    click(&bench, cx);
    bench.press("a", cx);
    assert!(is_recording(&bench, cx));
    bench.press("alt-a", cx);
    assert_eq!(took(&log), ["alt-a"]);
}

#[gpui_kit::test]
fn leaving_it_ends_it_without_a_change(cx: &mut TestAppContext) {
    let (bench, log) = bench(|recorder| recorder, cx);
    type Leave = fn(&Bench, &mut TestAppContext);
    let ways: [(&str, Leave); 3] = [
        ("a click on nothing", |bench, cx| {
            let nothing = point(px(500.), px(500.));
            bench.drag(nothing, nothing + point(px(1.), px(1.)), cx);
        }),
        ("another window", |bench, cx| bench.switch_away(cx)),
        ("the focus goes elsewhere", |bench, cx| {
            let field = bench.field.clone();
            bench.update(cx, |window, cx| field.focus(window, cx));
            bench.update(cx, |_, _| ());
        }),
    ];
    for (way, leave) in ways {
        click(&bench, cx);
        assert!(is_recording(&bench, cx), "{way}");
        leave(&bench, cx);
        assert!(!is_recording(&bench, cx), "{way}");
        assert!(field_has_focus(&bench, cx), "{way}");
        bench.press("ctrl-z", cx);
        assert_eq!(took(&log), ["undo"], "{way}");
    }
}

#[gpui_kit::test]
fn it_works_by_keyboard_and_keeps_the_focus_then(cx: &mut TestAppContext) {
    let (bench, log) = bench(|recorder| recorder, cx);
    bench.press("tab", cx);
    for key in ["enter", "space"] {
        bench.press(key, cx);
        assert!(is_recording(&bench, cx), "{key}");
        // The same keys can be recorded.
        bench.press(key, cx);
        assert!(!is_recording(&bench, cx), "{key}");
        assert_eq!(took(&log), [key]);
        let focused = bench.update(cx, |window, _| window.find("recorder").focused());
        assert_eq!(focused, Some(true));
    }
}

#[gpui_kit::test]
fn a_disabled_one_records_nothing(cx: &mut TestAppContext) {
    let (bench, log) = bench(|recorder| recorder.disabled(true), cx);
    click(&bench, cx);
    assert!(!is_recording(&bench, cx));
    bench.press("ctrl-z", cx);
    assert_eq!(took(&log), ["undo"]);
}

/// `pc-key-recorder` in the app: padding 12 and 14 and a border of 1, over the whole width, around a key of 4 and a line.
#[gpui_kit::test]
fn pcpanels_field(cx: &mut TestAppContext) {
    let field = || {
        div().w(px(300.)).child(
            KeyRecorder::new("recorder")
                .keys(["Z"])
                .hint("SET")
                .w_full(),
        )
    };
    let bench = open(pcpanel::style(), field, cx);
    let (width, height) = bench.size("recorder", cx);
    assert_eq!(width, 300.);
    let line = 13. * 1.3;
    let key = 4. + line + 4. + 1. + 2.;
    assert!((height - (12. + key + 12. + 2.)).abs() < 1., "{height}");
}

#[gpui_kit::test]
fn the_focus_goes_back_to_what_had_it_before_any_recorder(cx: &mut TestAppContext) {
    for order in [["below", "above"], ["above", "below"]] {
        let build = || {
            let both = ["above", "below"].map(KeyRecorder::new);
            div().w(px(300.)).children(both)
        };
        let bench = open(Style::plain(&Theme::default()), build, cx);
        let field = bench.field.clone();
        bench.update(cx, |window, cx| field.focus(window, cx));
        for id in order {
            bench.update(cx, |window, cx| window.click(id, cx));
        }
        bench.press("escape", cx);
        assert!(field_has_focus(&bench, cx), "{order:?}");
    }
}
