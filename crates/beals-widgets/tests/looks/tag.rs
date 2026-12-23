//! Tags and chips.

use beals_widgets::{Kind, Popover, Tag};
use gpui_kit::component::Icon;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{
    ElementId, InteractiveElement, ParentElement, Styled, TestAppContext, TestSupportExt, div, px,
};

use crate::{Log, open, pcpanel, tavo};

fn remove(id: &'static str) -> ElementId {
    ElementId::NamedChild(std::sync::Arc::new(id.into()), "remove".into())
}

#[gpui_kit::test]
fn tavos_tags_have_their_boxes(cx: &mut TestAppContext) {
    let p = tavo::Palette::dark();
    // As `(kind, height, fill, border)`.
    let kinds = [
        (Kind::DEFAULT, 20., 0x292e42ff, 0),
        (tavo::TAG_MONO, 16., 0x292e42ff, 0),
        (tavo::SET_HERE, 18., 0x2c3045ff, 0),
        (tavo::SET_IN, 22., 0x161720ff, 0x292e42ff),
        (tavo::ACTIVE_NOW, 20., 0x9ece6a22, 0),
        (tavo::LIST_KIND, 18., 0x292e4299, 0),
        (tavo::ON_MOUSE, 20., 0x9ece6a22, 0x9ece6a4d),
        (tavo::USED_BY, 22., 0x161720ff, 0x292e42ff),
    ];
    let build = move || {
        let tags = kinds.map(|(kind, ..)| Tag::new(kind, kind.0).dot(p.accent));
        div().flex().children(tags)
    };
    let bench = open(tavo::style(), build, cx);
    for (kind, height, fill, border) in kinds {
        let id = ElementId::Name(kind.0.into());
        assert_eq!(bench.size(id.clone(), cx).1, height, "{}", kind.0);
        assert_eq!(bench.boxed(id, cx), (fill, border), "{}", kind.0);
    }
}

#[gpui_kit::test]
fn chips_are_clicked_removed_and_opened(cx: &mut TestAppContext) {
    let log = Log::default();
    let to = log.clone();
    let build = move || {
        let say = |what: &'static str| {
            let to = to.clone();
            move || to.borrow_mut().push(what.to_owned())
        };
        let (left, dead, gone) = (say("left"), say("dead"), say("gone"));
        let toggle = |text: &'static str| Tag::new(pcpanel::TOGGLE, text);
        let popover = Popover::new("popover")
            .trigger(Tag::new(pcpanel::ADD, "Add"))
            .content(|_, _| div().id("inside").test_support().size(px(20.)));
        div()
            .flex()
            .child(toggle("Left").toggled(true).on_click(move |_, _, _| left()))
            .child(
                toggle("Dead")
                    .disabled(true)
                    .on_click(move |_, _, _| dead()),
            )
            .child(Tag::new(Kind::DEFAULT, "App").on_remove(move |_, _| gone()))
            .child(popover)
    };
    let bench = open(pcpanel::style(), build, cx);
    for id in ["Left", "Dead", "App"] {
        bench.update(cx, |window, cx| {
            window.click(ElementId::Name(id.into()), cx)
        });
    }
    let id = |name: &'static str| {
        let parent = std::sync::Arc::new(ElementId::Name(name.into()));
        ElementId::NamedChild(parent, "remove".into())
    };
    bench.update(cx, |window, cx| window.click(id("App"), cx));
    let took = || std::mem::take(&mut *log.borrow_mut());
    assert_eq!(took(), ["left", "gone"]);
    // A click leaves the focus there.
    bench.update(cx, |window, cx| window.blur(cx));
    for key in ["tab", "enter", "tab", "enter"] {
        bench.press(key, cx);
    }
    assert_eq!(took(), ["left", "gone"]);
    bench.update(cx, |window, _| {
        assert_eq!(window.find(id("App")).label(), Some("Remove App"));
    });
    let on = bench.boxed(ElementId::Name("Left".into()), cx);
    assert_eq!(on, (0xffb0201a, 0xffb02066));
    bench.update(cx, |window, cx| {
        window.click(ElementId::Name("Add".into()), cx)
    });
    assert_eq!(bench.size("inside", cx), (20., 20.));
}

#[gpui_kit::test]
fn a_dragged_chips_grip_is_nearer(cx: &mut TestAppContext) {
    let build = || {
        let chip = |id: &'static str| Tag::new(pcpanel::DRAG, "Same").id(id);
        let grip = Icon::empty().path("icons/grip.svg");
        div()
            .flex()
            .child(chip("bare"))
            .child(chip("grip").icon(grip))
            .child(chip("x").on_remove(|_, _| {}))
            .child(chip("own").on_remove(|_, _| {}).remove_id("own x"))
    };
    let bench = open(pcpanel::style(), build, cx);
    let [bare, grip, x] = ["bare", "grip", "x"].map(|id| bench.size(id, cx).0);
    // The icon of 12 and a gap of 4; the x of 11 and one of 5.
    assert!((grip - bare - 16.).abs() < 0.6, "{grip} {bare}");
    assert!((x - bare - 16.).abs() < 0.6, "{x} {bare}");
    assert_eq!(bench.size(remove("x"), cx).0, 11.);
    assert_eq!(bench.size("own x", cx).0, 11.);
}

#[gpui_kit::test]
fn removing_is_not_a_click_too(cx: &mut TestAppContext) {
    let log = Log::default();
    let to = log.clone();
    let build = move || {
        let say = |what: &'static str| {
            let to = to.clone();
            move || to.borrow_mut().push(what.to_owned())
        };
        let (left, gone, off) = (say("left"), say("gone"), say("off"));
        let opens = Tag::new(Kind::DEFAULT, "Opens").on_remove(move |_, _| off());
        let popover = Popover::new("popover")
            .trigger(opens)
            .content(|_, _| div().id("inside").test_support().size(px(20.)));
        let both = Tag::new(Kind::DEFAULT, "Both").suffix(" in call");
        div()
            .flex()
            .child(
                both.on_click(move |_, _, _| left())
                    .on_remove(move |_, _| gone()),
            )
            .child(popover)
    };
    let bench = open(pcpanel::style(), build, cx);
    bench.update(cx, |window, cx| window.click(remove("Both"), cx));
    bench.update(cx, |window, cx| window.click(remove("Opens"), cx));
    assert!(bench.update(cx, |window, _| window.try_find("inside").is_none()));
    assert_eq!(log.take(), ["gone", "off"]);
    bench.update(cx, |window, cx| window.blur(cx));
    for key in ["tab", "tab", "enter"] {
        bench.press(key, cx);
    }
    assert_eq!(log.take(), ["gone"]);
    bench.update(cx, |window, _| {
        assert_eq!(
            window.find(ElementId::Name("Both".into())).label(),
            Some("Both in call")
        );
    });
}
