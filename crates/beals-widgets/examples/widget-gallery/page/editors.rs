//! A picker, and one rule in both of its editors.

use beals_widgets::{
    Diagram, DiagramBox, MenuEntry, MenuItem, Picker, PickerItem, RuleChoice, RuleEdit, RuleEditor,
    RuleGroup, RuleItem, RuleJoin, RuleRow, RuleValue,
};
use gpui_kit::component::ActiveTheme;
use gpui_kit::{App, IntoElement, ParentElement, SharedString, Styled, Window, div, px};

use super::{Paper, group, row, set, state};

pub fn section(paper: Paper, window: &mut Window, cx: &mut App) -> impl IntoElement + use<> {
    let one = state("picked", SharedString::from("spotify"), window, cx);
    let many = state(
        "picked many",
        vec![SharedString::from("discord")],
        window,
        cx,
    );
    let (pick, change) = (set(&one), set(&many));
    let single = Picker::new("picker", apps())
        .selected([one.read(cx).clone()])
        .placeholder("Search apps")
        .on_pick(pick);
    let several = Picker::new("many picker", apps())
        .selected(many.read(cx).clone())
        .placeholder("Search apps")
        .on_change(change);
    let pickers = row(paper, "pickers")
        .items_start()
        .child(div().w(px(300.)).child(single))
        .child(div().w(px(300.)).child(several));

    let rule = state("rule", start(), window, cx);
    let shown = rule.read(cx).clone();
    let chosen = state("chosen box", None::<SharedString>, window, cx);
    let diagram = Diagram::new("diagram", Some(boxes(&shown, "rule", cx)))
        .selected(chosen.read(cx).clone())
        .on_select(set(&chosen))
        .menu(|_, _| vec![MenuEntry::from(MenuItem::new("An action", |_, _| {}))]);
    let fields = FIELDS.map(|(key, label, _)| RuleChoice::new(key, label));
    let editor = RuleEditor::new("rule editor", shown, fields, move |path, edit, _, cx| {
        rule.update(cx, |rule, cx| {
            apply(rule, path, edit);
            cx.notify();
        });
    });
    group("Pickers and rules")
        .child(pickers)
        .child(row(paper, "rule editor").child(div().flex_1().max_w(px(760.)).child(editor)))
        .child(
            row(paper, "diagram").child(div().flex_1().max_w(px(900.)).h(px(320.)).child(diagram)),
        )
}

fn apps() -> Vec<PickerItem> {
    let app = |key: &'static str, label: &'static str, detail: Option<&'static str>| {
        let mut item = PickerItem::new(key, label);
        item.detail = detail.map(Into::into);
        item
    };
    vec![
        app("spotify", "Spotify", None),
        app("discord", "Discord", None),
        app("firefox", "Firefox", None),
        app("speakers", "Speakers", Some("OUTPUT")),
        app(
            "headset",
            "A headset with a name too long for its row",
            Some("INPUT"),
        ),
        app("steam", "Steam", None),
        app("obs", "OBS Studio", None),
        app("terminal", "Terminal", None),
    ]
}

/// Each with whether its value is typed.
const FIELDS: [(&str, &str, bool); 3] = [
    ("title", "Title", true),
    ("app", "App", true),
    ("minimized", "Minimized", false),
];

fn start() -> RuleGroup {
    let mut mail = condition("title");
    mail.op = "contains".into();
    mail.value = RuleValue::Text("Mail".into(), Vec::new());
    let mut inside = RuleGroup {
        join: RuleJoin::Any,
        fixed: false,
        items: vec![RuleItem::Row(condition("minimized"))],
    };
    let text = "monitor.width / 2 > 1280";
    inside.items.push(RuleItem::Text {
        text: Some(text.into()),
        problem: None,
    });
    RuleGroup {
        join: RuleJoin::All,
        fixed: false,
        items: vec![RuleItem::Row(mail), RuleItem::Group(inside)],
    }
}

fn condition(field: &str) -> RuleRow {
    let is_typed = FIELDS.iter().any(|(key, _, typed)| *key == field && *typed);
    let mut ops = vec![
        RuleChoice::new("is", "is"),
        RuleChoice::new("is not", "is not"),
    ];
    let value = match is_typed {
        true => {
            ops.push(RuleChoice::new("contains", "contains"));
            RuleValue::Text(
                "".into(),
                vec![RuleChoice::new("current", "same as current")],
            )
        }
        false => {
            let choices = ["yes", "no"].map(|choice| RuleChoice::new(choice, choice));
            RuleValue::Choice("yes".into(), choices.into())
        }
    };
    RuleRow {
        field: field.to_owned().into(),
        op: "is".into(),
        ops,
        value,
        problem: None,
    }
}

fn apply(rule: &mut RuleGroup, path: &[usize], edit: RuleEdit) {
    let Some((&at, rest)) = path.split_first() else {
        match edit {
            RuleEdit::Join(join) => rule.join = join,
            RuleEdit::AddCondition => rule.items.push(RuleItem::Row(condition("title"))),
            RuleEdit::AddGroup => rule.items.push(RuleItem::Group(RuleGroup {
                join: RuleJoin::Any,
                fixed: false,
                items: vec![RuleItem::Row(condition("title"))],
            })),
            _ => {}
        }
        return;
    };
    if rest.is_empty() && edit == RuleEdit::Remove {
        rule.items.remove(at);
        return;
    }
    match (&mut rule.items[at], edit) {
        (RuleItem::Group(group), edit) => apply(group, rest, edit),
        (RuleItem::Text { text, .. }, RuleEdit::Text(new)) => *text = Some(new),
        (RuleItem::Row(row), RuleEdit::Field(field)) => *row = condition(&field),
        (RuleItem::Row(row), RuleEdit::Op(op)) => row.op = op,
        (RuleItem::Row(row), RuleEdit::Text(new)) => {
            row.problem = new.trim().is_empty().then(|| "It needs a value".into());
            if let RuleValue::Text(text, _) = &mut row.value {
                *text = new;
            }
        }
        (RuleItem::Row(row), RuleEdit::Choice(new)) => {
            row.value = match (&*new, &row.value) {
                ("typed", _) => condition(&row.field).value,
                ("current", _) => {
                    let choices = [("current", "same as current"), ("typed", "type a value")];
                    let choices = choices.map(|(key, label)| RuleChoice::new(key, label));
                    RuleValue::Choice(new, choices.into())
                }
                (_, RuleValue::Choice(_, choices) | RuleValue::Text(_, choices)) => {
                    RuleValue::Choice(new, choices.clone())
                }
            };
        }
        _ => {}
    }
}

fn boxes(rule: &RuleGroup, key: &str, cx: &App) -> DiagramBox {
    let theme = cx.theme();
    let node = |key: String, title: SharedString, color, mono, inputs| DiagramBox {
        key: key.into(),
        title,
        mark: Some(if mono { "?" } else { "✓" }.into()),
        color,
        mono,
        inputs,
    };
    let inputs = rule.items.iter().enumerate().map(|(at, item)| {
        let key = format!("{key}.{at}");
        let input = match item {
            RuleItem::Group(group) => boxes(group, &key, cx),
            RuleItem::Text { text, .. } => {
                let text = text.clone().unwrap_or_default();
                node(key, text, theme.muted_foreground, true, Vec::new())
            }
            RuleItem::Row(row) => {
                let (RuleValue::Text(value, _) | RuleValue::Choice(value, _)) = &row.value;
                let part = |part: &str, text: &SharedString, color| {
                    let part = node(
                        format!("{key}.{part}"),
                        text.clone(),
                        color,
                        true,
                        Vec::new(),
                    );
                    (SharedString::default(), part)
                };
                let parts = vec![
                    part("field", &row.field, theme.green),
                    part("value", value, theme.blue),
                ];
                node(key.clone(), row.op.clone(), theme.magenta, false, parts)
            }
        };
        (SharedString::default(), input)
    });
    let join = match rule.join {
        RuleJoin::All => "and",
        RuleJoin::Any => "or",
    };
    let inputs = inputs.collect();
    node(key.to_owned(), join.into(), theme.magenta, false, inputs)
}
