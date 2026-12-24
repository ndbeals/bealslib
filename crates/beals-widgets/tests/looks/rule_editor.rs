//! The editor of rules.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use beals_widgets::{
    RuleChoice, RuleEdit, RuleEditor, RuleGroup, RuleItem, RuleJoin, RuleRow, RuleValue, Style,
    Unfinished,
};
use gpui_kit::component::Theme;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{ElementId, ParentElement, SharedString, Styled, TestAppContext, div, px};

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

    fn with(unfinished: Option<Unfinished>, cx: &mut TestAppContext) -> Scene {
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
            let history = said.clone();
            let editor = RuleEditor::new("rule", rule, fields, move |path, edit, _, _| {
                said.borrow_mut().push((path.to_vec(), edit));
            });
            let editor = editor.on_history(move |redo, _, _| {
                let edit = RuleEdit::Text(if redo { "redo" } else { "undo" }.into());
                history.borrow_mut().push((Vec::new(), edit));
            });
            let editor = match &unfinished {
                Some(unfinished) => editor.unfinished(unfinished),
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
    fn typing(unfinished: &Unfinished, cx: &mut TestAppContext) -> Scene {
        let scene = Scene::with(Some(unfinished.clone()), cx);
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

fn unfinished() -> (Unfinished, Told) {
    let told = Told::default();
    let to = told.clone();
    let unfinished = Unfinished::default().on_change(move |is, _| to.borrow_mut().push(is));
    (unfinished, told)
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
    let scene = Scene::new(cx);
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
    let (unfinished, told) = unfinished();
    let scene = Scene::typing(&unfinished, cx);
    scene.type_text("d", cx);
    assert_eq!(told.take(), [true]);
    let given = scene.bench.update(cx, |window, cx| {
        unfinished.finish(window, cx);
        // At once: the app saves next.
        (scene.edits(), told.take())
    });
    assert_eq!(given, (vec![(vec![1, 0], text("a > bcd"))], vec![false]));
    // It is given once, also if the app turned it down.
    scene
        .bench
        .update(cx, |window, cx| unfinished.finish(window, cx));
    scene.blur(cx);
    assert!(scene.edits().is_empty() && told.take().is_empty());
}

#[gpui_kit::test]
fn nothing_is_left_to_ask_for_after_enter_or_a_blur(cx: &mut TestAppContext) {
    for enter in [true, false] {
        let (unfinished, told) = unfinished();
        let scene = Scene::typing(&unfinished, cx);
        match enter {
            true => scene.bench.press("enter", cx),
            false => scene.blur(cx),
        }
        assert_eq!(scene.edits(), [(vec![1, 0], text("a > bc"))]);
        assert_eq!(told.take(), [true, false]);
        scene
            .bench
            .update(cx, |window, cx| unfinished.finish(window, cx));
        // Nor when the page goes.
        scene.gone.set(true);
        scene.redraw(cx);
        assert!(scene.edits().is_empty() && told.take().is_empty());
    }
}

#[gpui_kit::test]
fn another_window_in_front_does_not_give_a_waiting_text(cx: &mut TestAppContext) {
    let (unfinished, told) = unfinished();
    let scene = Scene::typing(&unfinished, cx);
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
    let (unfinished, told) = unfinished();
    let scene = Scene::typing(&unfinished, cx);
    scene.bench.update(cx, |_, cx| unfinished.give_up(cx));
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
fn a_new_text_from_the_app_leaves_nothing_unfinished(cx: &mut TestAppContext) {
    let (unfinished, told) = unfinished();
    let scene = Scene::typing(&unfinished, cx);
    scene.rule.borrow_mut().items[1] = part("c > d");
    scene.redraw(cx);
    assert_eq!(told.take(), [true, false]);
    assert!(scene.edits().is_empty());
}

#[gpui_kit::test]
fn a_waiting_text_is_not_lost_with_its_page(cx: &mut TestAppContext) {
    let (unfinished, told) = unfinished();
    let scene = Scene::typing(&unfinished, cx);
    scene.gone.set(true);
    scene.redraw(cx);
    assert_eq!(scene.edits(), [(vec![1, 0], text("a > bc"))]);
    assert_eq!(told.take(), [true, false]);

    // One that is given up is.
    let scene = Scene::typing(&unfinished, cx);
    scene.bench.update(cx, |window, cx| {
        unfinished.give_up(cx);
        scene.gone.set(true);
        window.refresh();
    });
    scene.bench.settle(cx);
    assert!(scene.edits().is_empty());
}

#[gpui_kit::test]
fn a_window_that_closes_takes_a_waiting_text_with_it(cx: &mut TestAppContext) {
    let (unfinished, told) = unfinished();
    let scene = Scene::typing(&unfinished, cx);
    scene.bench.update(cx, |window, _| window.remove_window());
    cx.run_until_parked();
    assert!(scene.edits().is_empty());
    assert_eq!(told.take(), [true, false]);
}
