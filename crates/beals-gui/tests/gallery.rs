//! Draws the gallery example's settings in every layout and preset, headless, so that the example can't rot.
#![cfg(not(target_os = "macos"))]

#[path = "../examples/gallery/sample.rs"]
mod sample;

use std::cell::RefCell;
use std::fs;
use std::rc::Rc;

use beals_config::{ConfigFile, FileType, KeyPath, Value, check_field};
use beals_gui::settings::{
    self, Depth, FileStore, Form, FormEvent, Layout, Open, Options, Page, Preset, SaveMode,
    SearchStyle, SettingsView, key_path,
};
use beals_gui::testing::TestWindow;
use gpui_kit::component::v_flex;
use gpui_kit::{
    AppContext, Context, Entity, InteractiveElement, IntoElement, ParentElement,
    StatefulInteractiveElement, Styled, TestAppContext, Window, px, size,
};
use sample::{START, Sample};
use tempfile::TempDir;

/// A form of the sample's START, in a file of its own. The folder goes when it is dropped.
fn form(cx: &mut TestAppContext) -> (Entity<Form>, TempDir) {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("settings.toml");
    fs::write(&path, START).unwrap();
    let store = FileStore::<Sample>::open("beals-gui-test", path).expect("START opens");
    (cx.new(|_| Form::new(store)), folder)
}

/// The one window that every look is drawn in.
struct Gallery {
    window: TestWindow,
    view: Entity<SettingsView>,
    _folder: TempDir,
}

impl Gallery {
    fn open(cx: &mut TestAppContext) -> Gallery {
        let (form, folder) = form(cx);
        cx.update(|cx| {
            gpui_kit::init(cx);
            settings::init(cx);
        });
        let (window, view) = TestWindow::open(size(px(1200.), px(900.)), cx, move |window, cx| {
            cx.new(|cx| SettingsView::new(&form, sample::controls(), Preset::Desktop, window, cx))
        });
        Gallery {
            window,
            view,
            _folder: folder,
        }
    }

    /// Draws with these options, goes to the delay and checks that its row is there.
    fn check(&self, options: impl Into<Options>, look: &str, cx: &mut TestAppContext) {
        let options = options.into();
        self.view
            .update(cx, |view, cx| view.set_options(options, cx));
        self.window.settle(cx);
        self.window.update(cx, |window, cx| {
            self.view.update(cx, |view, cx| {
                view.show(&key_path("general.delay"), window, cx);
            });
        });
        self.window.settle(cx);
        assert!(self.window.has("setting:general.delay", cx), "{look}");
    }
}

/// An app's own layout: every section, one below the other.
fn custom() -> Layout {
    Layout::Custom(Rc::new(
        |page: &Page, window: &mut Window, cx: &mut Context<SettingsView>| {
            let sections = page.sections.iter();
            let sections: Vec<_> = sections
                .map(|section| page.section(section, true, window, cx))
                .collect();
            v_flex()
                .id("custom")
                .size_full()
                .overflow_y_scroll()
                .track_scroll(page.scroll_handle())
                .children(sections)
                .into_any_element()
        },
    ))
}

#[gpui_kit::test]
fn every_layout_draws_with_every_search_style(cx: &mut TestAppContext) {
    let folded = |open| Layout::Collapsible { open };
    let layouts = [
        ("scroll", Layout::Scroll),
        (
            "a page for each section",
            Layout::Pages {
                depth: Depth::Section,
            },
        ),
        (
            "a page for each subsection",
            Layout::Pages {
                depth: Depth::Subsection,
            },
        ),
        ("tabs", Layout::Tabs),
        ("folded, the first open", folded(Open::First)),
        ("folded, all open", folded(Open::All)),
        ("folded, none open", folded(Open::None)),
        ("folded, one at a time", folded(Open::One)),
        ("drill down", Layout::DrillDown),
        ("custom", custom()),
    ];
    let searches = [
        Some(SearchStyle::Filter),
        Some(SearchStyle::Results),
        Some(SearchStyle::First),
        None,
    ];
    let gallery = Gallery::open(cx);
    for (name, layout) in layouts {
        for search in searches {
            let options = Options {
                layout: layout.clone(),
                search,
                ..Preset::Desktop.into()
            };
            gallery.check(options, &format!("{name}, {search:?}"), cx);
        }
    }
}

#[gpui_kit::test]
fn every_preset_draws(cx: &mut TestAppContext) {
    let gallery = Gallery::open(cx);
    for preset in [
        Preset::Desktop,
        Preset::Pages,
        Preset::Compact,
        Preset::Live,
    ] {
        gallery.check(preset, &format!("{preset:?}"), cx);
    }
}

#[gpui_kit::test]
fn a_save_changes_only_what_was_changed(cx: &mut TestAppContext) {
    let (form, folder) = form(cx);
    let saves = Rc::new(RefCell::new(0));
    let counted = saves.clone();
    cx.update(|cx| {
        cx.subscribe(&form, move |_, event: &FormEvent, _| {
            if matches!(event, FormEvent::Saved(_)) {
                *counted.borrow_mut() += 1;
            }
        })
        .detach();
    });
    form.update(cx, |form, cx| {
        form.set_save_mode(SaveMode::Draft);
        form.set(&key_path("general.delay"), Value::Int(200), cx);
        form.save(cx);
    });
    cx.run_until_parked();
    assert_eq!(*saves.borrow(), 1);
    assert!(START.contains("delay = 150"));
    let saved = fs::read_to_string(folder.path().join("settings.toml")).unwrap();
    assert_eq!(saved, START.replacen("delay = 150", "delay = 200", 1));
}

#[test]
fn the_start_and_the_defaults_are_good() {
    let start = Sample::read(START).expect("START has no errors");
    assert!(start.problems.is_empty(), "{:?}", start.problems);
    let defaults = Sample::default().to_value();
    check_field(&Sample::shape(), &KeyPath::default(), &defaults).expect("the defaults fit");
}
