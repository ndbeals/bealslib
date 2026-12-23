//! Notices.

use std::rc::Rc;
use std::time::Duration;

use beals_widgets::{Kind, Notice, NoticeAction, Style, notice};
use gpui_kit::component::WindowExt;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{TestAppContext, div};

use crate::{Bench, Log, hex, open, pcpanel, tavo};

fn shown(style: Style, what: Notice, cx: &mut TestAppContext) -> Bench {
    let bench = open(style, div, cx);
    bench.update(cx, |window, cx| notice(what, window, cx));
    bench.settle(cx);
    bench
}

fn count(bench: &Bench, cx: &mut TestAppContext) -> usize {
    bench.update(cx, |window, cx| window.notifications(cx).len())
}

fn wait(bench: &Bench, seconds: u64, cx: &mut TestAppContext) {
    // The kit counts in small steps, while it draws.
    for _ in 0..seconds * 10 {
        cx.executor().advance_clock(Duration::from_millis(100));
        bench.update(cx, |window, cx| window.simulate_next_frame(cx));
    }
}

#[gpui_kit::test]
fn notices_have_the_apps_boxes(cx: &mut TestAppContext) {
    // The kind, how wide the row in it is, its fill and its border. PCPanel-rs's tints are opaque here: notices stack.
    let cases = [
        (tavo::style(), Kind::DEFAULT, 0x1a1b26ff, 0x3d4462ff),
        (pcpanel::style(), Kind::DEFAULT, 0x16181dff, 0x2a2e37ff),
        (pcpanel::style(), Kind::SUCCESS, 0x192823ff, 0x3be06a4d),
        (pcpanel::style(), Kind::DANGER, 0x281d23ff, 0xf252684d),
    ];
    for (style, kind, fill, border) in cases {
        let bench = shown(style, Notice::new(kind, "Saved"), cx);
        // 380, less the border.
        assert_eq!(bench.size("notice", cx).0, 378.);
        let quads = bench.update(cx, |window, _| window.painted_quads());
        assert!(quads.iter().any(|quad| hex(quad.border_color) == border));
        let mut fills = quads.iter().filter_map(|quad| quad.background.as_solid());
        assert!(fills.any(|is| hex(is) == fill), "{fill:x} {quads:#?}");
    }
}

#[gpui_kit::test]
fn a_notice_leaves_by_itself_unless_it_stays(cx: &mut TestAppContext) {
    let bench = shown(tavo::style(), Notice::new(Kind::DEFAULT, "Saved"), cx);
    assert_eq!(count(&bench, cx), 1);
    wait(&bench, 7, cx);
    assert_eq!(count(&bench, cx), 0);

    let mut stays = Notice::new(Kind::WARNING, "Look here");
    stays.stays = true;
    let bench = shown(tavo::style(), stays, cx);
    wait(&bench, 7, cx);
    assert_eq!(count(&bench, cx), 1);
}

#[gpui_kit::test]
fn a_notices_action_runs_and_closes_it(cx: &mut TestAppContext) {
    let log = Log::default();
    let to = log.clone();
    let mut error = Notice::new(Kind::DANGER, "Couldn't save");
    error.detail = Some("The disk is full".into());
    error.stays = true;
    error.action = Some(NoticeAction {
        label: "Report this".into(),
        on_click: Rc::new(move |_, _| to.borrow_mut().push("report".into())),
    });
    let bench = shown(pcpanel::style(), error, cx);
    bench.update(cx, |window, _| {
        assert_eq!(window.find("notice").label(), Some("Couldn't save"));
        let detail = window.find("notice-detail");
        assert_eq!(detail.label(), Some("The disk is full"));
    });
    // Twice: the second one while it slides away.
    for _ in 0..2 {
        bench.update(cx, |window, cx| window.click("notice-action", cx));
    }
    wait(&bench, 1, cx);
    assert_eq!(*log.borrow(), ["report"]);
    assert_eq!(count(&bench, cx), 0);
}

#[gpui_kit::test]
fn a_notices_action_has_the_keys_too(cx: &mut TestAppContext) {
    let log = Log::default();
    let to = log.clone();
    let mut error = Notice::new(Kind::DANGER, "Couldn't save");
    error.action = Some(NoticeAction {
        label: "Report this".into(),
        on_click: Rc::new(move |_, _| to.borrow_mut().push("report".into())),
    });
    let bench = shown(pcpanel::style(), error, cx);
    bench.update(cx, |window, cx| window.focus(&bench.field, cx));
    // The first one is on the notices, which then stay.
    for key in ["tab", "tab", "enter"] {
        bench.press(key, cx);
    }
    assert_eq!(*log.borrow(), ["report"]);
}
