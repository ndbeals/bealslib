//! Pictures of the gallery, drawn without a window or a desktop:
//! `cargo run -p beals-widgets --example widget-gallery -- --shots <folder>`.

use std::error::Error;
use std::fs;
use std::path::Path;
use std::time::Duration;

use beals_gui::testing::Picture;
use gpui_kit::component::ThemeMode;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{App, AppContext, Window, px, size};

use super::page::looks::{Icons, Look, PICTURES, load_fonts};
use super::page::{self, Page};

const SECTIONS: [&str; 8] = [
    "buttons", "switches", "popups", "colours", "fields", "editors", "messages", "settings",
];

type Act = fn(&mut Window, &mut App);

/// A section with something open, under the pointer or with the keyboard's focus.
const STATES: [(&str, &str, Act); 16] = [
    ("buttons", "tooltip", |window, cx| {
        window.hover("icon Normal", cx);
    }),
    ("buttons", "focus", |window, cx| tabs(4, window, cx)),
    ("fields", "focus", |window, cx| tabs(4, window, cx)),
    ("fields", "recording", |window, cx| {
        window.click("recorder", cx);
    }),
    ("popups", "popover", |window, cx| {
        window.click("popover button", cx);
    }),
    ("popups", "popover-above", |window, cx| {
        window.click("above button", cx);
    }),
    ("popups", "select", |window, cx| {
        window.click("default select", cx);
    }),
    ("popups", "select-rich", |window, cx| {
        window.click("rich select", cx);
    }),
    ("popups", "select-long", |window, cx| {
        window.click("long select", cx);
    }),
    ("popups", "menu", |window, cx| {
        window.click("menu button", cx);
        // To "More", past the one that is off, and into it.
        for key in ["down", "down", "right"] {
            window.press(key, cx);
        }
    }),
    ("popups", "context-menu", |window, cx| {
        window.right_click("area", cx);
    }),
    ("colours", "picker", |window, cx| {
        window.click("colour picker", cx);
    }),
    ("colours", "picker-full", |window, cx| {
        window.click("full picker", cx);
    }),
    ("messages", "notices", |window, cx| {
        // Each look has its own kinds.
        for kind in ["default", "success", "warning", "danger"] {
            let button = gpui_kit::SharedString::from(format!("{kind} notice"));
            if window.try_find(button.clone()).is_some() {
                window.click(button, cx);
            }
        }
    }),
    ("messages", "dialog", |window, cx| {
        window.click("dialog", cx);
    }),
    ("messages", "dialog-danger", |window, cx| {
        window.click("danger dialog", cx);
    }),
];

fn tabs(times: usize, window: &mut Window, cx: &mut App) {
    for _ in 0..times {
        window.press("tab", cx);
    }
}

/// A picture of each section, desktop and narrow, and of each state, in each look: `<section>[-<state>]-<look>-<mode>.png`.
pub fn run(folder: &Path) -> Result<(), Box<dyn Error>> {
    fs::create_dir_all(folder)?;
    for (look, mode, suffix) in PICTURES {
        let file = |name: String| folder.join(format!("{name}-{suffix}.png"));
        for section in SECTIONS {
            let desktop = file(section.to_owned());
            draw(look, mode, section, (1100., 0.), None, &desktop)?;
            let narrow = file(format!("{section}-narrow"));
            draw(look, mode, section, (480., 0.), None, &narrow)?;
        }
        for (section, state, act) in STATES {
            // Room for what opens below.
            let to = file(format!("{section}-{state}"));
            draw(look, mode, section, (1100., 720.), Some(act), &to)?;
        }
    }
    Ok(())
}

/// `size` is the width and the least height: the picture is as tall as the section.
fn draw(
    look: Look,
    mode: ThemeMode,
    section: &'static str,
    (width, least): (f32, f32),
    act: Option<Act>,
    to: &Path,
) -> Result<(), Box<dyn Error>> {
    // A first one, tall enough for any of them, to measure it.
    let mut whole = open(look, mode, section, (width, 4000.))?;
    let height = whole.update(|window, _| window.find("only").bounds().bottom())?;
    drop(whole);
    let height = f32::from(height + px(24.)).max(least);

    let mut picture = open(look, mode, section, (width, height))?;
    if let Some(act) = act {
        let before = picture.pixels()?;
        picture.update(act)?;
        // A tooltip waits.
        picture.wait(Duration::from_secs(1))?;
        if picture.pixels()? == before {
            return Err(format!("{}: nothing happened", to.display()).into());
        }
    }
    Ok(picture.save(to)?)
}

fn open(
    look: Look,
    mode: ThemeMode,
    section: &'static str,
    (width, height): (f32, f32),
) -> Result<Picture, Box<dyn Error>> {
    let init = |cx: &mut App| {
        page::init(cx);
        load_fonts(cx)
    };
    let picture = Picture::open(
        size(px(width), px(height)),
        Icons,
        init,
        |missing, window, cx| {
            cx.new(|cx| {
                let mut page = Page::new(&missing, window, cx);
                (page.look, page.mode, page.only) = (look, mode, Some(section));
                page.apply(cx);
                page
            })
        },
    )?;
    Ok(picture)
}
