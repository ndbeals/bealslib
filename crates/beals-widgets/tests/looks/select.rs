//! Selects.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use beals_widgets::{Dimmed, Entry, Row, Select, Style};
use gpui_kit::component::{Theme, ThemeColor};
use gpui_kit::test::TestWindowExt;
use gpui_kit::{
    ElementId, InteractiveElement, ParentElement, Styled, TestAppContext, TestSupportExt, div, px,
};

use super::{Bench, Log, color, fill, open, pcpanel, tavo};

fn part(id: &'static str, name: &'static str) -> ElementId {
    ElementId::NamedChild(Arc::new(id.into()), name.into())
}

fn row(label: &'static str) -> ElementId {
    part("pick", label)
}

fn shows(bench: &Bench, id: ElementId, cx: &mut TestAppContext) -> bool {
    bench.update(cx, |window, _| window.try_find(id).is_some())
}

fn click(bench: &Bench, id: impl Into<ElementId>, cx: &mut TestAppContext) {
    bench.update(cx, |window, cx| window.click(id, cx));
}

/// One that keeps its value, and logs it.
struct Picks {
    bench: Bench,
    log: Log,
}

impl Picks {
    fn new(
        style: Style,
        entries: Vec<Entry<&'static str>>,
        change: impl Fn(Select<&'static str>) -> Select<&'static str> + 'static,
        cx: &mut TestAppContext,
    ) -> Picks {
        let log = Log::default();
        let value = Rc::new(RefCell::new(None));
        let bench = {
            let log = log.clone();
            let build = move || {
                let (log, set) = (log.clone(), value.clone());
                let select = Select::new("pick", entries.clone(), *value.borrow());
                let select = select.on_change(move |value, window, _| {
                    log.borrow_mut().push(value.to_owned());
                    *set.borrow_mut() = Some(value);
                    window.refresh();
                });
                div().w(px(200.)).child(change(select))
            };
            open(style, build, cx)
        };
        Picks { bench, log }
    }

    fn keys(&self, keys: &str, cx: &mut TestAppContext) {
        for key in keys.split(' ') {
            self.bench.press(key, cx);
        }
    }

    fn picked(&self) -> Vec<String> {
        self.log.take()
    }

    fn is_open(&self, cx: &mut TestAppContext) -> bool {
        shows(&self.bench, row("list"), cx)
    }
}

fn plain() -> Style {
    Style::plain(&Theme::default())
}

fn fruit() -> Vec<Entry<&'static str>> {
    let mut off = Row::new("blueberry", "Blueberry");
    off.off = true;
    vec![
        Entry::new("apple", "Apple"),
        Entry::new("banana", "Banana"),
        off.into(),
        Entry::Line,
        Entry::new("cherry", "Cherry"),
        Entry::new("blackberry", "Blackberry"),
    ]
}

#[gpui_kit::test]
fn tavos_selects(cx: &mut TestAppContext) {
    let build = || {
        let one =
            |id| Select::new(id, [Entry::new(1, "One"), Entry::new(2, "Two")], Some(1)).fill();
        div()
            .w(px(200.))
            .child(one("normal"))
            .child(one("sunken").kind(tavo::SUNKEN))
            .child(one("flat").kind(tavo::FLAT))
            .child(one("mini").kind(tavo::MINI))
            .child(one("off").disabled(true))
            .child(Dimmed::new(one("dimmed").disabled(true)))
    };
    let bench = open(tavo::style(), build, cx);
    let mut looks = |id: &'static str| {
        let (width, height) = bench.size(id, cx);
        assert_eq!(width, 200.);
        let quad = bench.quad(id, cx);
        let bounds = bench.update(cx, |window, _| window.find(id).bounds());
        let quads = bench.painted(bounds, cx);
        let inside = quads.iter().map(|quad| quad.background);
        (height, inside.collect::<Vec<_>>(), quad.border_color)
    };
    let has = |(height, inside, _): (f32, Vec<_>, _), hex| {
        assert!(inside.contains(&fill(hex).unwrap()), "{inside:?}");
        height
    };
    assert_eq!(looks("normal").2, color(0x292e42ff));
    assert_eq!(has(looks("normal"), 0x1a1b26ff), 28.);
    assert_eq!(has(looks("sunken"), 0x161720ff), 28.);
    assert_eq!(looks("mini").0, 22.);
    assert_eq!(looks("off").2, color(0x292e42ff).opacity(0.5));
    assert_eq!(looks("dimmed").2, color(0x292e42ff));
    // Nothing is painted for the flat one.
    assert_eq!(bench.size("flat", cx).1, 24.);

    click(&bench, "normal", cx);
    let (list, field) = (part("normal", "list"), part("normal", "One"));
    let bounds = |id: ElementId, cx: &mut TestAppContext| {
        bench.update(cx, |window, _| window.find(id).bounds())
    };
    let trigger = bounds("normal".into(), cx);
    let list = bounds(list, cx);
    assert_eq!(list.size.width, px(200.));
    assert_eq!(list.top(), trigger.bottom() + px(6.));
    assert_eq!(Some(bench.quad(field, cx).background), fill(0x2c3045ff));
    let other = part("normal", "Two");
    bench.hover(other.clone(), cx);
    let faint = color(0x2c3045ff).opacity(0.7).into();
    assert_eq!(bench.quad(other, cx).background, faint);
}

#[gpui_kit::test]
fn pcpanels_select(cx: &mut TestAppContext) {
    let entries = || {
        let mut main = Row::new(1, "Gaming");
        main.badge = Some("MAIN".into());
        let mut off = Row::new(3, "Off");
        off.off = true;
        [main, Row::new(2, "Work"), off].map(Entry::from)
    };
    let build = move || {
        Select::new("pick", entries(), Some(1))
            .prefix("PROFILE")
            .footer("New profile", None, |_, _| {})
    };
    let bench = open(pcpanel::style(), build, cx);
    let quad = bench.quad("pick", cx);
    assert_eq!(quad.border_color, color(0x2a2e37ff));
    bench.hover("pick", cx);
    assert_eq!(bench.quad("pick", cx).border_color, color(0x3a3f4bff));
    click(&bench, "pick", cx);
    let mut inside = |label| bench.quad(row(label), cx).background;
    assert_eq!(inside("Gaming"), color(0xffb020ff).opacity(0.1).into());
    bench.hover(row("Work"), cx);
    let mut inside = |label| bench.quad(row(label), cx).background;
    assert_eq!(Some(inside("Work")), fill(0x23262eff));
    // At least as wide as the field, and 160.
    let field = bench.size("pick", cx).0;
    assert!(bench.size(row("list"), cx).0 >= field.max(160.));
    assert!(shows(&bench, row("+footer"), cx));
}

#[gpui_kit::test]
fn a_click_picks_and_closes(cx: &mut TestAppContext) {
    let picks = Picks::new(plain(), fruit(), |select| select, cx);
    let bench = &picks.bench;
    click(bench, "pick", cx);
    click(bench, row("Cherry"), cx);
    assert_eq!(picks.picked(), ["cherry"]);
    assert!(!picks.is_open(cx));
    click(bench, "pick", cx);
    // Off.
    click(bench, row("Blueberry"), cx);
    assert!(picks.picked().is_empty());
    assert!(picks.is_open(cx));
    click(bench, "field", cx);
    assert!(!picks.is_open(cx));
}

#[gpui_kit::test]
fn the_keys_of_a_list(cx: &mut TestAppContext) {
    let picks = Picks::new(plain(), fruit(), |select| select, cx);
    picks.keys("tab tab", cx);
    let focused = |cx: &mut TestAppContext| picks.bench.update(cx, |window, cx| window.focused(cx));
    let field = focused(cx);
    // Down opens it, with nothing chosen yet.
    picks.keys("down", cx);
    assert!(picks.is_open(cx));
    assert_ne!(focused(cx), field);
    picks.keys("down down enter", cx);
    assert_eq!(picks.picked(), ["banana"]);
    assert_eq!(focused(cx), field);
    // It starts at the value, and passes the one that is off and the line.
    picks.keys("enter down enter", cx);
    assert_eq!(picks.picked(), ["cherry"]);
    picks.keys("space home enter", cx);
    assert_eq!(picks.picked(), ["apple"]);
    picks.keys("up end enter", cx);
    assert_eq!(picks.picked(), ["blackberry"]);
    // Letters go on from the row before.
    picks.keys("enter b enter", cx);
    assert_eq!(picks.picked(), ["banana"]);
    picks.keys("enter b space", cx);
    assert_eq!(picks.picked(), ["blackberry"]);
    picks.keys("enter up escape", cx);
    assert!(picks.picked().is_empty());
    assert!(!picks.is_open(cx));
    assert_eq!(focused(cx), field);
}

#[gpui_kit::test]
fn a_search_finds_labels_and_details(cx: &mut TestAppContext) {
    let mut detailed = Row::new("yeti", "Yeti");
    detailed.detail = Some("default".into());
    let entries = vec![
        Entry::Heading("Fruit".into()),
        Entry::new("apple", "Apple"),
        Entry::new("banana", "Banana"),
        Entry::Line,
        Entry::Heading("Mics".into()),
        detailed.into(),
    ];
    let picks = Picks::new(plain(), entries, |select| select.searchable(true), cx);
    let bench = &picks.bench;
    let typed = |text: &str, cx: &mut TestAppContext| {
        bench.update(cx, |window, cx| window.input(text, cx));
    };
    let rows = |cx: &mut TestAppContext| {
        let all = ["Apple", "Banana", "Yeti"];
        all.map(|label| shows(bench, row(label), cx))
    };
    click(bench, "pick", cx);
    assert_eq!(rows(cx), [true; 3]);
    typed("DEF", cx);
    assert_eq!(rows(cx), [false, false, true]);
    picks.keys("enter", cx);
    assert_eq!(picks.picked(), ["yeti"]);
    // The next time it is empty.
    click(bench, "pick", cx);
    assert_eq!(rows(cx), [true; 3]);
    typed("a", cx);
    picks.keys("down enter", cx);
    assert_eq!(picks.picked(), ["banana"]);
    click(bench, "pick", cx);
    typed("zzz", cx);
    assert_eq!(rows(cx), [false; 3]);
    picks.keys("enter", cx);
    assert!(picks.picked().is_empty() && picks.is_open(cx));
    picks.keys("escape", cx);
    assert!(!picks.is_open(cx));
}

#[gpui_kit::test]
fn typed_text_and_the_footer(cx: &mut TestAppContext) {
    let log = Log::default();
    let change = {
        let log = log.clone();
        move |select: Select<&'static str>| {
            let (opened, more) = (log.clone(), log.clone());
            select
                .custom(|text| if text == "kiwi" { "own kiwi" } else { "other" })
                .footer("More", None, move |_, _| {
                    more.borrow_mut().push("more".into())
                })
                .on_open_change(move |open, _, _| opened.borrow_mut().push(open.to_string()))
        }
    };
    let picks = Picks::new(plain(), fruit(), change, cx);
    let bench = &picks.bench;
    let typed = |text: &str, cx: &mut TestAppContext| {
        bench.update(cx, |window, cx| window.input(text, cx));
    };
    click(bench, "pick", cx);
    assert!(!shows(bench, row("+custom"), cx));
    typed("kiwi", cx);
    assert!(shows(bench, row("+custom"), cx));
    picks.keys("enter", cx);
    assert_eq!(picks.picked(), ["own kiwi"]);
    // What there is isn't offered again.
    click(bench, "pick", cx);
    typed("APPLE", cx);
    assert!(!shows(bench, row("+custom"), cx));
    click(bench, row("+footer"), cx);
    assert!(!picks.is_open(cx));
    assert_eq!(log.take(), ["true", "false", "true", "more", "false"]);
}

#[gpui_kit::test]
fn a_long_list_opens_at_its_value(cx: &mut TestAppContext) {
    let build = || {
        let entries = (0..100).map(|n| Entry::new(n, format!("Row {n}")));
        div()
            .w(px(200.))
            .child(Select::new("pick", entries, Some(80)))
    };
    let bench = open(plain(), build, cx);
    click(&bench, "pick", cx);
    let inside = |label, cx: &mut TestAppContext| {
        bench.update(cx, |window, _| {
            let list = window.find(row("list")).bounds();
            let row = window.find(row(label)).bounds();
            row.top() >= list.top() && row.bottom() <= list.bottom()
        })
    };
    assert!(bench.size(row("list"), cx).1 < 340.);
    assert!(inside("Row 80", cx));
    bench.press("home", cx);
    assert!(inside("Row 0", cx) && !inside("Row 80", cx));
    bench.press("up", cx);
    assert!(inside("Row 99", cx));
}

#[gpui_kit::test]
fn a_disabled_select_stays_shut(cx: &mut TestAppContext) {
    let picks = Picks::new(plain(), fruit(), |select| select.disabled(true), cx);
    click(&picks.bench, "pick", cx);
    assert!(!picks.is_open(cx));
    picks.keys("tab tab down", cx);
    assert!(!picks.is_open(cx));
}

#[gpui_kit::test]
fn tavos_divided_list_starts_with_a_blank(cx: &mut TestAppContext) {
    let entries = || vec![Entry::new(1, "One"), Entry::Line, Entry::new(2, "Two")];
    let build = move || {
        let select = |id, entries| Select::new(id, entries, Some(1)).searchable(id == "found");
        div()
            .child(select("plain", vec![Entry::new(1, "One")]))
            .child(select("divided", entries()))
            .child(select("found", entries()))
    };
    let bench = open(tavo::style(), build, cx);
    let above = |id: &'static str, label, cx: &mut TestAppContext| {
        bench.update(cx, |window, _| {
            let list = window.find(part(id, "options")).bounds();
            (window.find(part(id, label)).bounds().top() - list.top()).as_f32()
        })
    };
    click(&bench, "plain", cx);
    assert_eq!(above("plain", "One", cx), 0.);
    bench.press("escape", cx);
    click(&bench, "divided", cx);
    assert_eq!(above("divided", "One", cx), 7.);
    bench.press("escape", cx);
    // Also above the only part that a search leaves.
    click(&bench, "found", cx);
    bench.update(cx, |window, cx| window.input("two", cx));
    assert_eq!(above("found", "Two", cx), 7.);
}

#[gpui_kit::test]
fn enter_without_a_lit_row(cx: &mut TestAppContext) {
    let more = Log::default();
    let to = more.clone();
    let change = move |select: Select<&'static str>| {
        let to = to.clone();
        let more = move |_: &mut _, _: &mut _| to.borrow_mut().push("more".into());
        select.searchable(true).footer("More", None, more)
    };
    let picks = Picks::new(plain(), fruit(), change, cx);
    let bench = &picks.bench;
    click(bench, "pick", cx);
    click(bench, row("Cherry"), cx);
    assert_eq!(picks.picked(), ["cherry"]);
    // The pointer went over a row and away: the value, not the first row.
    click(bench, "pick", cx);
    bench.hover(row("Banana"), cx);
    bench.hover("field", cx);
    picks.keys("enter", cx);
    assert_eq!(picks.picked(), ["cherry"]);
    // Nothing is found: not the footer.
    click(bench, "pick", cx);
    bench.update(cx, |window, cx| window.input("zzz", cx));
    picks.keys("enter", cx);
    assert!(picks.is_open(cx) && more.borrow().is_empty());
    // Only by going there.
    picks.keys("down enter", cx);
    assert_eq!(more.take(), ["more"]);
}

#[gpui_kit::test]
fn a_list_goes_where_there_is_room(cx: &mut TestAppContext) {
    let build = |rows: u32, above: f32| {
        move || {
            let entries = (0..rows).map(|n| Entry::new(n, format!("Row {n}")));
            let select = Select::new("pick", entries, Some(rows - 1));
            div().mt(px(above)).w(px(200.)).child(select)
        }
    };
    let bench = open(tavo::style(), build(5, 0.), cx);
    let height = bench.update(cx, |window, _| f32::from(window.viewport_size().height));
    let places = |bench: &Bench, cx: &mut TestAppContext| {
        click(bench, "pick", cx);
        bench.settle(cx);
        bench.update(cx, |window, _| {
            let list = window.find(row("list")).bounds();
            (window.find("pick").bounds(), list)
        })
    };
    let (field, list) = places(&bench, cx);
    assert_eq!(list.top(), field.bottom() + px(6.));

    let bench = open(tavo::style(), build(5, height - 150.), cx);
    let (field, list) = places(&bench, cx);
    assert_eq!(list.bottom(), field.top() - px(6.));

    // On neither side: fewer rows, with the value in view.
    let tall = move || {
        let entries = (0..100).map(|n| Entry::new(n, format!("Row {n}")));
        let select = Select::new("pick", entries, Some(99));
        let select = select.look(|look| look.max_height = px(5000.));
        div().mt(px(height / 2.)).w(px(200.)).child(select)
    };
    let bench = open(tavo::style(), tall, cx);
    let (field, list) = places(&bench, cx);
    assert!(
        list.top() >= px(7.) && list.bottom() <= field.top() - px(5.),
        "{list:?}"
    );
    let last = bench.update(cx, |window, _| window.find(row("Row 99")).bounds());
    assert!(last.top() >= list.top() && last.bottom() <= list.bottom());
}

#[gpui_kit::test]
fn a_list_closes_when_its_select_is_disabled(cx: &mut TestAppContext) {
    let off = Rc::new(std::cell::Cell::new(false));
    let now = off.clone();
    let picks = Picks::new(
        plain(),
        fruit(),
        move |select| select.disabled(now.get()),
        cx,
    );
    click(&picks.bench, "pick", cx);
    assert!(picks.is_open(cx));
    for disabled in [true, false] {
        off.set(disabled);
        picks.bench.update(cx, |window, _| window.refresh());
        assert!(!picks.is_open(cx));
    }
}

#[gpui_kit::test]
fn tavos_list_has_one_lit_row(cx: &mut TestAppContext) {
    let picks = Picks::new(tavo::style(), fruit(), |select| select, cx);
    let bench = &picks.bench;
    click(bench, "pick", cx);
    click(bench, row("Apple"), cx);
    click(bench, "pick", cx);
    let lit = |cx: &mut TestAppContext| {
        ["Apple", "Banana"].map(|label| bench.boxed(row(label), cx).0 == 0x2c3045ff)
    };
    bench.hover("field", cx);
    assert_eq!(lit(cx), [true, false]);
    picks.keys("down", cx);
    assert_eq!(lit(cx), [false, true]);
}

#[gpui_kit::test]
fn the_pointer_takes_the_light_from_the_value(cx: &mut TestAppContext) {
    let light = Style::plain(&Theme::from(&*ThemeColor::light()));
    let picks = Picks::new(light, fruit(), |select| select, cx);
    let bench = &picks.bench;
    click(bench, "pick", cx);
    click(bench, row("Apple"), cx);
    click(bench, "pick", cx);
    let lit = |cx: &mut TestAppContext| {
        ["Apple", "Banana"].map(|label| bench.boxed(row(label), cx).0 != 0)
    };
    bench.hover(row("Banana"), cx);
    assert_eq!(lit(cx), [false, true]);
    bench.hover(row("Apple"), cx);
    assert_eq!(lit(cx), [true, false]);
    bench.hover("field", cx);
    assert_eq!(lit(cx), [true, false]);
}

#[gpui_kit::test]
fn a_list_is_as_wide_as_its_rows(cx: &mut TestAppContext) {
    const LABEL: &str = "A much longer label than the field";
    for style in [plain(), tavo::style()] {
        let build = || {
            let mut row = Row::new(1, LABEL);
            // It takes several lines before the list gets too wide.
            row.doc = Some("Some words about it. ".repeat(9).into());
            let rows = [row.into(), Entry::new(2, "Short")];
            let select = Select::new("pick", rows, None).fill();
            let label = div().id("label").test_support().text_size(px(14.));
            div()
                .flex()
                .flex_col()
                .items_start()
                .child(label.child(LABEL))
                .child(div().w(px(120.)).child(select))
        };
        let bench = open(style, build, cx);
        click(&bench, "pick", cx);
        let label = bench.size("label", cx).0;
        assert!(label > 120. && bench.size("pick", cx).0 == 120.);
        bench.update(cx, |window, _| {
            let list = window.find(row("list")).bounds();
            let short = window.find(row("Short")).bounds();
            let row = window.find(row(LABEL)).bounds();
            assert!(row.size.width >= px(label), "{row:?} for {label}");
            assert!(list.size.width < px(400.), "{list:?}");
            assert!(row.left() >= list.left() && row.right() <= list.right());
            assert!(row.size.height > short.size.height * 3.);
        });
    }
}

#[gpui_kit::test]
fn a_list_and_its_hint_are_cut_where_there_is_no_room(cx: &mut TestAppContext) {
    let label: &'static str = "A label that goes on and on ".repeat(20).leak();
    for style in [plain(), tavo::style(), pcpanel::style()] {
        for (long, id) in [(true, label), (false, "One")] {
            let build = move || {
                let select = Select::new("pick", [Entry::new(1, id)], None);
                let select = select.custom(|_| 2);
                div().w(px(80.)).child(select.fill())
            };
            let bench = open(style.clone(), build, cx);
            click(&bench, "pick", cx);
            bench.settle(cx);
            bench.update(cx, |window, _| {
                let list = window.find(row("list")).bounds();
                let room = window.viewport_size().width - px(16.);
                assert!(list.left() >= px(8.) && list.size.width <= room, "{list:?}");
                assert_eq!(list.size.width == room, long, "{list:?}");
                assert!(window.find(row(id)).bounds().right() <= list.right());
                let texts = gpui_kit::base::test_support::texts(window);
                let hint = texts.iter().find(|text| text.text().starts_with("Filter"));
                assert!(hint.expect("the hint").bounds().right() <= list.right());
            });
        }
    }
}

#[gpui_kit::test]
fn the_first_match_is_lit_as_in_the_app(cx: &mut TestAppContext) {
    for (style, fills) in [(tavo::style(), true), (pcpanel::style(), false)] {
        let picks = Picks::new(style, fruit(), |select| select.searchable(true), cx);
        let bench = &picks.bench;
        click(bench, "pick", cx);
        bench.update(cx, |window, cx| window.input("a", cx));
        let mut lit = |label| bench.boxed(row(label), cx).0 != 0;
        assert_eq!((lit("Apple"), lit("Banana")), (fills, false));
        // The first Down lights the one after a lit one, else the first.
        picks.keys("down", cx);
        let mut lit = |label| bench.boxed(row(label), cx).0 != 0;
        assert_eq!((lit("Apple"), lit("Banana")), (!fills, fills));
        // Enter takes the first match, lit or not.
        picks.keys("escape", cx);
        click(bench, "pick", cx);
        bench.update(cx, |window, cx| window.input("a", cx));
        picks.keys("enter", cx);
        assert_eq!(picks.picked(), ["apple"]);
    }
}

#[gpui_kit::test]
fn a_held_key_chooses_no_row(cx: &mut TestAppContext) {
    for (key, searches) in [("enter", false), ("space", false), ("enter", true)] {
        let picks = Picks::new(plain(), fruit(), move |s| s.searchable(searches), cx);
        picks.bench.update(cx, |window, cx| window.focus_next(cx));
        picks.bench.hold(key, cx);
        assert!(picks.picked().is_empty(), "{key} {searches}");
        assert!(picks.is_open(cx), "{key} {searches}");
        // A press of its own does, once.
        picks.bench.hold(key, cx);
        assert_eq!(picks.picked(), ["apple"], "{key} {searches}");
        // Its repeats don't open the list again, and the next press does.
        assert!(!picks.is_open(cx), "{key} {searches}");
        picks.bench.press(key, cx);
        assert!(picks.is_open(cx), "{key} {searches}");
    }
}
