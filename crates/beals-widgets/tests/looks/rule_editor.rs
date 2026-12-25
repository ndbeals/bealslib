//! The editor of rules.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use beals_widgets::{
    PendingInput, RuleChoice, RuleEdit, RuleEditor, RuleGroup, RuleItem, RuleJoin, RuleRow,
    RuleValue, Style,
};
use gpui_kit::component::Theme;
use gpui_kit::component::input::Enter;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{
    App, ElementId, InteractiveElement, ParentElement, SharedString, Styled, TestAppContext,
    Window, div, px,
};

use crate::{Bench, open};

type Edits = Rc<RefCell<Vec<(Vec<usize>, RuleEdit)>>>;

struct Scene {
    bench: Bench,
    rule: Rc<RefCell<RuleGroup>>,
    edits: Edits,
    /// The app shows another page.
    gone: Rc<Cell<bool>>,
}

fn choices(names: &[&'static str]) -> Vec<RuleChoice> {
    names
        .iter()
        .map(|name| RuleChoice::new(*name, *name))
        .collect()
}

fn typed(text: &'static str) -> RuleItem {
    RuleItem::Row(RuleRow {
        field: "title".into(),
        op: "is".into(),
        ops: choices(&["is", "contains"]),
        value: RuleValue::Text(text.into(), Vec::new()),
        problem: None,
    })
}

impl Scene {
    /// "Mail", and in a group of its own a part that is only text.
    fn new(cx: &mut TestAppContext) -> Scene {
        Scene::with(None, cx)
    }

    fn with(pending: Option<PendingInput>, cx: &mut TestAppContext) -> Scene {
        let text = part("a > b");
        let group = |join, items| RuleGroup {
            join,
            fixed: false,
            items,
        };
        let inside = RuleItem::Group(group(RuleJoin::Any, vec![text]));
        let rule = group(RuleJoin::All, vec![typed("Mail"), inside]);
        let (rule, edits) = (Rc::new(RefCell::new(rule)), Edits::default());
        let gone = Rc::new(Cell::new(false));
        let (shown, said, left) = (rule.clone(), edits.clone(), gone.clone());
        let build = move || {
            let (rule, said) = (shown.borrow().clone(), said.clone());
            let fields = choices(&["title", "app"]);
            let (history, last) = (said.clone(), said.clone());
            let editor = RuleEditor::new("rule", rule, fields, move |path, edit, _, _| {
                said.borrow_mut().push((path.to_vec(), edit));
            });
            let editor = editor.on_edit_at_close(move |path, edit, _| {
                last.borrow_mut().push((path.to_vec(), edit));
            });
            let editor = editor.on_history(move |redo, _, _| {
                let edit = RuleEdit::Text(if redo { "redo" } else { "undo" }.into());
                history.borrow_mut().push((Vec::new(), edit));
            });
            let editor = match &pending {
                Some(pending) => editor.pending(pending),
                None => editor,
            };
            div().w(px(700.)).children((!left.get()).then_some(editor))
        };
        let bench = open(Style::plain(&Theme::default()), build, cx);
        Scene {
            bench,
            rule,
            edits,
            gone,
        }
    }

    /// The same, with "c" typed at the end of the text.
    fn typing(pending: &PendingInput, cx: &mut TestAppContext) -> Scene {
        let scene = Scene::with(Some(pending.clone()), cx);
        scene.click("value 1.0", cx);
        scene.bench.press("end", cx);
        scene.type_text("c", cx);
        assert!(scene.edits().is_empty());
        scene
    }

    fn redraw(&self, cx: &mut TestAppContext) {
        self.bench.update(cx, |window, _| window.refresh());
        self.bench.settle(cx);
    }

    fn blur(&self, cx: &mut TestAppContext) {
        let field = self.bench.field.clone();
        self.bench.update(cx, |window, cx| window.focus(&field, cx));
        self.bench.settle(cx);
    }

    fn click(&self, name: &'static str, cx: &mut TestAppContext) {
        let id = ElementId::NamedChild(std::sync::Arc::new("rule".into()), name.into());
        self.bench.update(cx, |window, cx| window.click(id, cx));
        self.bench.settle(cx);
    }

    fn type_text(&self, text: &str, cx: &mut TestAppContext) {
        self.bench.update(cx, |window, cx| window.input(text, cx));
        self.bench.settle(cx);
    }

    fn edits(&self) -> Vec<(Vec<usize>, RuleEdit)> {
        std::mem::take(&mut self.edits.borrow_mut())
    }
}

fn text(text: &str) -> RuleEdit {
    RuleEdit::Text(SharedString::from(text.to_owned()))
}

/// One that has no lists.
fn part(text: &'static str) -> RuleItem {
    RuleItem::Text {
        text: Some(text.into()),
        problem: None,
    }
}

type Told = Rc<RefCell<Vec<bool>>>;

fn pending() -> (PendingInput, Told) {
    let told = Told::default();
    let to = told.clone();
    let pending = PendingInput::default().on_change(move |is, _| to.borrow_mut().push(is));
    (pending, told)
}

#[gpui_kit::test]
fn a_value_is_given_at_every_letter_and_a_text_at_enter(cx: &mut TestAppContext) {
    let scene = Scene::new(cx);
    scene.click("value 0", cx);
    scene.bench.press("end", cx);
    scene.type_text("s", cx);
    assert_eq!(scene.edits(), [(vec![0], text("Mails"))]);

    scene.click("value 1.0", cx);
    scene.bench.press("end", cx);
    scene.type_text("c", cx);
    // Half a text is no rule.
    let waiting = scene.edits();
    assert!(
        waiting.iter().all(|(path, _)| *path != [1, 0]),
        "{waiting:?}"
    );
    scene.bench.press("enter", cx);
    scene.bench.settle(cx);
    assert_eq!(scene.edits().last(), Some(&(vec![1, 0], text("a > bc"))));
}

#[gpui_kit::test]
fn a_text_comes_before_the_edit_of_another_part(cx: &mut TestAppContext) {
    let scene = Scene::new(cx);
    scene.click("value 1.0", cx);
    scene.bench.press("end", cx);
    scene.type_text("c", cx);
    scene.edits();
    scene.click("add", cx);
    let edits = scene.edits();
    assert_eq!(edits.first(), Some(&(vec![1, 0], text("a > bc"))));
    assert_eq!(edits.last(), Some(&(vec![], RuleEdit::AddCondition)));
}

#[gpui_kit::test]
fn a_new_rule_from_the_app_replaces_what_is_typed(cx: &mut TestAppContext) {
    let scene = Scene::new(cx);
    scene.click("value 0", cx);
    scene.bench.press("end", cx);
    scene.type_text("s", cx);
    scene.edits();
    // The app didn't take that, and has another now: an undo.
    scene.rule.borrow_mut().items[0] = typed("Post");
    scene.bench.update(cx, |window, _| window.refresh());
    scene.bench.settle(cx);
    scene.bench.press("end", cx);
    scene.type_text("!", cx);
    assert_eq!(scene.edits(), [(vec![0], text("Post!"))]);
}

#[gpui_kit::test]
fn the_keys_for_undo_work_after_a_click(cx: &mut TestAppContext) {
    // Also if a text field had the focus, whose own undo they are.
    for typed in [false, true] {
        let scene = Scene::new(cx);
        if typed {
            scene.click("value 0", cx);
            scene.type_text("s", cx);
        }
        scene.click("add", cx);
        scene.edits();
        for (keys, said) in [
            ("ctrl-z", "undo"),
            ("ctrl-y", "redo"),
            ("ctrl-shift-z", "redo"),
        ] {
            scene.bench.press(keys, cx);
            assert_eq!(scene.edits(), [(vec![], text(said))], "{keys}");
        }
    }
}

#[gpui_kit::test]
fn an_edit_by_the_keyboard_keeps_its_place(cx: &mut TestAppContext) {
    let scene = Scene::new(cx);
    scene.rule.borrow_mut().items.insert(1, typed("Post"));
    scene.redraw(cx);
    let press = |keys: &str, cx: &mut TestAppContext| {
        for key in keys.split(' ') {
            scene.bench.press(key, cx);
            scene.bench.settle(cx);
        }
        scene.edits()
    };
    // To the list before the field. It opens again without a Tab.
    scene.click("value 0", cx);
    for _ in 0..2 {
        let edits = press("shift-tab enter down enter", cx);
        assert_eq!(edits, [(vec![0], RuleEdit::Op("contains".into()))]);
        press("tab", cx);
    }
    // To the button after it. The next row comes in its place.
    assert_eq!(press("tab enter", cx), [(vec![0], RuleEdit::Remove)]);
    scene.rule.borrow_mut().items.remove(0);
    scene.redraw(cx);
    assert_eq!(press("enter", cx), [(vec![0], RuleEdit::Remove)]);
    assert_eq!(press("ctrl-z", cx), [(vec![], text("undo"))]);
    // The button is gone with the last one.
    scene.rule.borrow_mut().items.clear();
    scene.redraw(cx);
    assert_eq!(press("ctrl-z", cx), [(vec![], text("undo"))]);
}

#[gpui_kit::test]
fn parts_are_added_and_removed_in_their_group(cx: &mut TestAppContext) {
    let scene = Scene::new(cx);
    for (name, path, edit) in [
        ("add-group 1", vec![1], RuleEdit::AddGroup),
        ("remove 0", vec![0], RuleEdit::Remove),
        ("remove 1", vec![1], RuleEdit::Remove),
    ] {
        scene.click(name, cx);
        assert_eq!(scene.edits(), [(path, edit)], "{name}");
    }
}

#[gpui_kit::test]
fn a_waiting_text_is_given_when_the_app_asks(cx: &mut TestAppContext) {
    let (pending, told) = pending();
    let scene = Scene::typing(&pending, cx);
    scene.type_text("d", cx);
    assert_eq!(told.take(), [true]);
    let given = scene.bench.update(cx, |window, cx| {
        pending.finish(Some(window), cx);
        // At once: the app saves next.
        (scene.edits(), told.take())
    });
    assert_eq!(given, (vec![(vec![1, 0], text("a > bcd"))], vec![false]));
    // It is given once, also if the app turned it down.
    scene
        .bench
        .update(cx, |window, cx| pending.finish(Some(window), cx));
    scene.blur(cx);
    assert!(scene.edits().is_empty() && told.take().is_empty());
}

#[gpui_kit::test]
fn nothing_is_left_to_ask_for_after_enter_or_a_blur(cx: &mut TestAppContext) {
    for enter in [true, false] {
        let (pending, told) = pending();
        let scene = Scene::typing(&pending, cx);
        match enter {
            true => scene.bench.press("enter", cx),
            false => scene.blur(cx),
        }
        assert_eq!(scene.edits(), [(vec![1, 0], text("a > bc"))]);
        assert_eq!(told.take(), [true, false]);
        scene
            .bench
            .update(cx, |window, cx| pending.finish(Some(window), cx));
        // Nor when the page goes.
        scene.gone.set(true);
        scene.redraw(cx);
        assert!(scene.edits().is_empty() && told.take().is_empty());
    }
}

#[gpui_kit::test]
fn another_window_in_front_does_not_give_a_waiting_text(cx: &mut TestAppContext) {
    let (pending, told) = pending();
    let scene = Scene::typing(&pending, cx);
    scene.bench.switch_away(cx);
    assert!(scene.edits().is_empty());
    assert_eq!(told.take(), [true]);
    // The field has the focus again.
    scene.type_text("d", cx);
    scene.blur(cx);
    assert_eq!(scene.edits(), [(vec![1, 0], text("a > bcd"))]);
}

#[gpui_kit::test]
fn a_text_that_is_given_up_is_the_rules_again(cx: &mut TestAppContext) {
    let (pending, told) = pending();
    let scene = Scene::typing(&pending, cx);
    scene.bench.update(cx, |_, cx| pending.give_up(cx));
    assert_eq!(told.take(), [true, false]);
    scene.bench.settle(cx);
    scene.blur(cx);
    assert!(scene.edits().is_empty());
    // The field works on, from the rule's text.
    scene.click("value 1.0", cx);
    scene.bench.press("end", cx);
    scene.type_text("!", cx);
    scene.bench.press("enter", cx);
    assert_eq!(scene.edits(), [(vec![1, 0], text("a > b!"))]);
    assert_eq!(told.take(), [true, false]);
}

#[gpui_kit::test]
fn a_new_text_from_the_app_leaves_nothing_pending(cx: &mut TestAppContext) {
    let (pending, told) = pending();
    let scene = Scene::typing(&pending, cx);
    scene.rule.borrow_mut().items[1] = part("c > d");
    scene.redraw(cx);
    assert_eq!(told.take(), [true, false]);
    assert!(scene.edits().is_empty());
}

#[gpui_kit::test]
fn a_waiting_text_is_not_lost_with_its_page(cx: &mut TestAppContext) {
    let (pending, told) = pending();
    let scene = Scene::typing(&pending, cx);
    scene.gone.set(true);
    scene.redraw(cx);
    assert_eq!(scene.edits(), [(vec![1, 0], text("a > bc"))]);
    assert_eq!(told.take(), [true, false]);

    // One that is given up is.
    let scene = Scene::typing(&pending, cx);
    scene.bench.update(cx, |window, cx| {
        pending.give_up(cx);
        scene.gone.set(true);
        window.refresh();
    });
    scene.bench.settle(cx);
    assert!(scene.edits().is_empty());
}

#[gpui_kit::test]
fn a_waiting_text_is_not_lost_with_its_window(cx: &mut TestAppContext) {
    for gives_up in [false, true] {
        let (pending, told) = pending();
        let scene = Scene::typing(&pending, cx);
        scene.bench.update(cx, |window, cx| {
            if gives_up {
                pending.give_up(cx);
            }
            window.remove_window();
        });
        cx.run_until_parked();
        let given = (!gives_up).then(|| (vec![1, 0], text("a > bc")));
        assert_eq!(scene.edits(), Vec::from_iter(given));
        assert_eq!(told.take(), [true, false]);
    }
}

/// The app saves at Enter too, before or after the field has the key.
fn enter_that_asks(asks_first: bool, cx: &mut TestAppContext) {
    let (edits, asked) = (Edits::default(), Rc::new(Cell::new(0)));
    let (pending, _) = pending();
    let (said, count) = (edits.clone(), asked.clone());
    let build = move || {
        let rule = RuleGroup {
            join: RuleJoin::All,
            fixed: true,
            items: vec![part("a > b")],
        };
        let said = said.clone();
        let editor = RuleEditor::new("rule", rule, [], move |path, edit, _, _| {
            said.borrow_mut().push((path.to_vec(), edit));
        });
        let (asks, count) = (pending.clone(), count.clone());
        let ask = move |_: &Enter, window: &mut Window, cx: &mut App| {
            count.set(count.get() + 1);
            asks.finish(Some(window), cx);
            cx.propagate();
        };
        let page = div().w(px(700.)).child(editor.pending(&pending));
        match asks_first {
            true => page.capture_action(ask),
            false => page.on_action(ask),
        }
    };
    let bench = open(Style::plain(&Theme::default()), build, cx);
    let id = ElementId::NamedChild(std::sync::Arc::new("rule".into()), "value 0".into());
    bench.update(cx, |window, cx| window.click(id, cx));
    bench.press("end", cx);
    bench.update(cx, |window, cx| window.input("c", cx));
    // The app refuses it, and Enter gives it again.
    for _ in 0..3 {
        bench.press("enter", cx);
        assert_eq!(asked.take(), 1);
        assert_eq!(edits.take(), [(vec![0], text("a > bc"))]);
    }
}

#[gpui_kit::test]
fn a_text_is_given_once_at_an_enter_that_asks_for_it_first(cx: &mut TestAppContext) {
    enter_that_asks(true, cx);
}

#[gpui_kit::test]
fn a_text_is_given_once_at_an_enter_that_asks_for_it_last(cx: &mut TestAppContext) {
    enter_that_asks(false, cx);
}

/// Where an app can save for the last time. The window's widgets are still there then.
#[gpui_kit::test]
fn a_waiting_text_is_given_once_to_an_app_that_asks_as_the_window_closes(cx: &mut TestAppContext) {
    let (pending, _) = pending();
    let scene = Scene::typing(&pending, cx);
    let (edits, given) = (scene.edits.clone(), Edits::default());
    let to = given.clone();
    cx.update(|cx| {
        let closed = cx.on_window_closed(move |cx, _| {
            pending.finish(None, cx);
            to.borrow_mut().append(&mut edits.borrow_mut());
        });
        closed.detach();
    });
    scene.bench.update(cx, |window, _| window.remove_window());
    cx.run_until_parked();
    assert_eq!(given.take(), [(vec![1, 0], text("a > bc"))]);
    assert!(scene.edits().is_empty());
}

/// Escape in a dialog, or a rule that is deleted: its path would be another rule's.
#[gpui_kit::test]
fn a_waiting_text_goes_with_an_editor_whose_app_does_not_ask_for_it(cx: &mut TestAppContext) {
    for closes in [false, true] {
        let scene = Scene::new(cx);
        scene.click("value 1.0", cx);
        scene.type_text("c", cx);
        if closes {
            scene.bench.update(cx, |window, _| window.remove_window());
            cx.run_until_parked();
        } else {
            scene.gone.set(true);
            scene.redraw(cx);
        }
        assert!(scene.edits().is_empty(), "closes: {closes}");
    }
}

#[gpui_kit::test]
fn a_late_value_leaves_what_was_typed_since(cx: &mut TestAppContext) {
    let scene = Scene::new(cx);
    let comes_back = |text, cx: &mut TestAppContext| {
        scene.rule.borrow_mut().items[0] = typed(text);
        scene.redraw(cx);
    };
    scene.click("value 0", cx);
    scene.bench.press("end", cx);
    scene.type_text("a", cx);
    scene.type_text("b", cx);
    comes_back("Maila", cx);
    scene.type_text("c", cx);
    assert_eq!(scene.edits().last(), Some(&(vec![0], text("Mailabc"))));
    // Back to what the rule had at first, which the app has to hear of too.
    for _ in 0..3 {
        scene.bench.press("backspace", cx);
    }
    assert_eq!(scene.edits().last(), Some(&(vec![0], text("Mail"))));
    comes_back("Mail", cx);
    // An undo is no late one.
    comes_back("Maila", cx);
    scene.type_text("d", cx);
    assert_eq!(scene.edits().last(), Some(&(vec![0], text("Mailad"))));
}
