//! The editor of rules.

use std::cell::RefCell;
use std::rc::Rc;

use beals_widgets::{
    RuleChoice, RuleEdit, RuleEditor, RuleGroup, RuleItem, RuleJoin, RuleRow, RuleValue, Style,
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
        let text = RuleItem::Text {
            text: Some("a > b".into()),
            problem: None,
        };
        let group = |join, items| RuleGroup {
            join,
            fixed: false,
            items,
        };
        let inside = RuleItem::Group(group(RuleJoin::Any, vec![text]));
        let rule = group(RuleJoin::All, vec![typed("Mail"), inside]);
        let (rule, edits) = (Rc::new(RefCell::new(rule)), Edits::default());
        let (shown, said) = (rule.clone(), edits.clone());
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
            div().w(px(700.)).child(editor)
        };
        let bench = open(Style::plain(&Theme::default()), build, cx);
        Scene { bench, rule, edits }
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
