//! A key that is held on after its press did its work.

use std::cell::Cell;
use std::rc::Rc;

use beals_widgets::{
    Button, Checkbox, Confirm, Dialog, Entry, Input, Select, Style, Switch, dialog_is_open,
    open_dialog,
};
use gpui_kit::component::Theme;
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::{
    AnyElement, App, AppContext, Entity, IntoElement, KeyBinding, KeyDownEvent, KeyUpEvent,
    Keystroke, ParentElement, PlatformInput, TestAppContext, Window, actions, div,
};

use super::{Bench, Log, open};

actions!(press_tests, [Go]);

fn plain() -> Style {
    Style::plain(&Theme::default())
}

fn down(bench: &Bench, key: &'static str, is_held: bool, cx: &mut TestAppContext) {
    let event = KeyDownEvent {
        keystroke: Keystroke::parse(key).unwrap(),
        is_held,
        prefer_character_input: false,
    };
    bench.update(cx, |window, cx| {
        window.dispatch_event(PlatformInput::KeyDown(event), cx);
    });
    bench.settle(cx);
}

fn up(bench: &Bench, key: &'static str, cx: &mut TestAppContext) {
    let keystroke = Keystroke::parse(key).unwrap();
    bench.update(cx, |window, cx| {
        window.dispatch_event(PlatformInput::KeyUp(KeyUpEvent { keystroke }), cx);
    });
    bench.settle(cx);
}

fn ask(window: &mut Window, cx: &mut App) {
    let mut dialog = Dialog::new("Sure?", |_, _| div());
    dialog.confirm = Some(Confirm::new("Yes"));
    open_dialog(dialog, window, cx).detach();
}

/// Each opens the dialog. The Enter that confirms that is held on, with the focus back on what opened it.
#[gpui_kit::test]
fn an_enter_that_confirmed_a_dialog_presses_nothing_on_the_page(cx: &mut TestAppContext) {
    type Build = fn(&Entity<InputState>) -> AnyElement;
    let builds: [(&str, Build); 4] = [
        ("button", |_| {
            let button = Button::new("one").label("Delete");
            button
                .on_click(|_, window, cx| ask(window, cx))
                .into_any_element()
        }),
        ("switch", |_| {
            let switch = Switch::new("one", false);
            switch
                .on_change(|_, window, cx| ask(window, cx))
                .into_any_element()
        }),
        ("checkbox", |_| {
            let checkbox = Checkbox::new("one", false);
            checkbox
                .on_change(|_, window, cx| ask(window, cx))
                .into_any_element()
        }),
        ("field", |state| Input::new(state).into_any_element()),
    ];
    for (name, build) in builds {
        let state = Rc::new(std::cell::RefCell::new(None::<Entity<InputState>>));
        let shown = state.clone();
        let page = move || div().children(shown.borrow().as_ref().map(build));
        let bench = open(plain(), page, cx);
        bench.update(cx, |window, cx| {
            let field = cx.new(|cx| InputState::new(window, cx));
            let enter = window.subscribe(&field, cx, |_, event: &InputEvent, window, cx| {
                if matches!(event, InputEvent::PressEnter { .. }) {
                    ask(window, cx);
                }
            });
            enter.detach();
            *state.borrow_mut() = Some(field);
            window.refresh();
        });
        bench.press("tab", cx);
        bench.press("tab", cx);
        let is_up = |cx: &mut TestAppContext| bench.update(cx, dialog_is_open);
        bench.press("enter", cx);
        bench.settle(cx);
        assert!(is_up(cx), "{name}");
        down(&bench, "enter", false, cx);
        assert!(!is_up(cx), "{name}");
        for _ in 0..3 {
            down(&bench, "enter", true, cx);
        }
        up(&bench, "enter", cx);
        assert!(!is_up(cx), "{name}");
        bench.press("enter", cx);
        bench.settle(cx);
        assert!(is_up(cx), "{name}: a press of its own");
    }
}

#[gpui_kit::test]
fn a_release_that_never_comes_blocks_no_press(cx: &mut TestAppContext) {
    for key in ["enter", "space"] {
        let log = Log::default();
        let build = {
            let log = log.clone();
            move || {
                let log = log.clone();
                let select = Select::new("pick", [Entry::new(1, "One")], None);
                select.on_change(move |_, _, _| log.borrow_mut().push("picked".into()))
            }
        };
        let bench = open(plain(), build, cx);
        bench.press("tab", cx);
        bench.press("tab", cx);
        for _ in 0..2 {
            // One opens the list, the next chooses.
            down(&bench, key, false, cx);
            bench.switch_away(cx);
            assert!(log.borrow().is_empty());
            down(&bench, key, false, cx);
            bench.switch_away(cx);
            assert_eq!(log.take(), ["picked"], "{key}");
        }
    }
}

#[gpui_kit::test]
fn the_apps_own_binding_gets_each_press_once(cx: &mut TestAppContext) {
    let count = Rc::new(Cell::new(0));
    let counts = count.clone();
    let build = || Button::new("one").label("One").on_click(|_, _, _| {});
    cx.update(|cx| {
        cx.bind_keys([KeyBinding::new("enter", Go, None)]);
        cx.on_action(move |_: &Go, _| counts.set(counts.get() + 1));
    });
    let bench = open(plain(), build, cx);
    let field = bench.field.clone();
    bench.update(cx, |window, cx| field.focus(window, cx));
    // Away from it, repeats and all.
    down(&bench, "enter", false, cx);
    down(&bench, "enter", true, cx);
    assert_eq!(count.replace(0), 2);
    bench.update(cx, |window, cx| window.focus_next(cx));
    down(&bench, "enter", true, cx);
    assert_eq!(count.get(), 0);
    down(&bench, "enter", false, cx);
    assert_eq!(count.get(), 1);
    // And its own repeats.
    down(&bench, "enter", true, cx);
    assert_eq!(count.get(), 2);
}

/// In a window that had no key yet. No frame comes between the keys, as nothing asks for one.
#[gpui_kit::test]
fn enter_after_a_key_that_draws_nothing_reaches_the_field(cx: &mut TestAppContext) {
    let state = Rc::new(std::cell::RefCell::new(None::<Entity<InputState>>));
    let shown = state.clone();
    let page = move || div().children(shown.borrow().as_ref().map(Input::new));
    let bench = open(plain(), page, cx);
    let count = Rc::new(Cell::new(0));
    let counts = count.clone();
    bench.update(cx, |window, cx| {
        let field = cx.new(|cx| InputState::new(window, cx));
        let enter = window.subscribe(&field, cx, move |_, event: &InputEvent, _, _| {
            if matches!(event, InputEvent::PressEnter { .. }) {
                counts.set(counts.get() + 1);
            }
        });
        enter.detach();
        field.update(cx, |field, cx| field.focus(window, cx));
        *state.borrow_mut() = Some(field);
        window.refresh();
    });
    bench.update(cx, |window, cx| {
        for key in ["f5", "enter", "enter", "enter"] {
            let keystroke = Keystroke::parse(key).unwrap();
            let down = KeyDownEvent {
                keystroke: keystroke.clone(),
                is_held: false,
                prefer_character_input: false,
            };
            window.dispatch_event(PlatformInput::KeyDown(down), cx);
            window.dispatch_event(PlatformInput::KeyUp(KeyUpEvent { keystroke }), cx);
        }
    });
    assert_eq!(count.get(), 3);
}

/// The control gives the focus to something of the app's own, where nothing watches the keys. A second Enter there gives it back.
#[gpui_kit::test]
fn an_enter_held_on_since_the_apps_own_part_presses_nothing(cx: &mut TestAppContext) {
    type Build = fn(Log) -> AnyElement;
    let builds: [(&str, Build); 3] = [
        ("button", |log| {
            let button = Button::new("one").label("One");
            let button = button.on_click(move |_, _, _| log.borrow_mut().push("pressed".into()));
            button.into_any_element()
        }),
        ("switch", |log| {
            let switch = Switch::new("one", false);
            let switch = switch.on_change(move |_, _, _| log.borrow_mut().push("pressed".into()));
            switch.into_any_element()
        }),
        ("select", |log| {
            let select = Select::new("one", [Entry::new(1, "One")], None);
            let opened =
                move |_, _: &mut Window, _: &mut App| log.borrow_mut().push("pressed".into());
            select.on_open_change(opened).into_any_element()
        }),
    ];
    for (name, build) in builds {
        let log = Log::default();
        let logs = log.clone();
        let bench = open(plain(), move || build(logs.clone()), cx);
        let field = bench.field.clone();
        bench.update(cx, |window, cx| field.focus(window, cx));
        bench.press("tab", cx);
        down(&bench, "enter", false, cx);
        bench.update(cx, |window, cx| field.focus(window, cx));
        up(&bench, "enter", cx);
        down(&bench, "enter", false, cx);
        log.take();
        bench.update(cx, |window, cx| window.focus_next(cx));
        for _ in 0..3 {
            down(&bench, "enter", true, cx);
        }
        up(&bench, "enter", cx);
        assert!(log.borrow().is_empty(), "{name}");
        bench.press("enter", cx);
        assert_eq!(log.take(), ["pressed"], "{name}: a press of its own");
    }
}
