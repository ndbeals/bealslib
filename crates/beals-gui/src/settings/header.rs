//! The search field and the switches above a page.

use gpui_kit::component::{ActiveTheme, h_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::{AnyElement, Context, IntoElement, ParentElement, Styled, div, rems};

use super::SettingsView;
use super::parts::{Field, switch};

/// Nothing, if the options have none of it.
pub(super) fn header(view: &SettingsView, cx: &mut Context<SettingsView>) -> Option<AnyElement> {
    let options = view.options();
    let search = options.search.is_some().then(|| {
        let id = "settings:search";
        let input = Field::new(id, "Search settings", &view.search, view.controls()).search();
        let place = div().flex_grow_1().flex_shrink_1().flex_basis(rems(12.));
        place.min_w_0().max_w(rems(28.)).child(input)
    });
    // Only if there is something behind it.
    let advanced = (options.advanced_switch && view.has_advanced()).then(|| {
        let label = match view.advanced_changed(cx) {
            // Hidden ones that aren't at their default: nobody should have to hunt for them.
            count if count > 0 && !view.advanced() => format!("Advanced ({count} changed)"),
            _ => "Advanced".to_owned(),
        };
        let change = cx.listener(|view, on: &bool, _, cx| view.set_advanced(*on, cx));
        switch(
            "settings:advanced",
            label,
            view.advanced(),
            view.controls(),
            change,
        )
    });
    let changed = options.changed_switch.then(|| {
        let change = cx.listener(|view, on: &bool, _, cx| view.set_only_changed(*on, cx));
        let on = view.only_changed();
        switch(
            "settings:only-changed",
            "Only changed",
            on,
            view.controls(),
            change,
        )
    });
    let has_switches = advanced.is_some() || changed.is_some();
    if search.is_none() && !has_switches {
        return None;
    }
    let bar = h_flex()
        .flex_none()
        .w_full()
        .px_4()
        .py_2()
        .flex_wrap()
        .map(|bar| match search {
            Some(_) => bar.justify_between(),
            None => bar.justify_end(),
        })
        .gap_x_4()
        .gap_y_2()
        .border_b_1()
        .border_color(cx.theme().border)
        .children(search)
        .when(has_switches, |bar| {
            let switches = h_flex().flex_wrap().gap_x_4().gap_y_2();
            bar.child(switches.children(changed).children(advanced))
        });
    Some(bar.into_any_element())
}

#[cfg(test)]
mod tests {
    use beals_config::{FileType, Value};
    use gpui_kit::component::button::Button;
    use gpui_kit::test::{TestQueryExt, TestWindowExt};
    use gpui_kit::{Entity, TestAppContext};

    use crate::settings::testing::{Page, open_view};
    use crate::settings::{
        Controls, Depth, Layout, Open, Options, Preset, SearchStyle, SettingsView, key_path,
    };

    #[derive(Clone, Debug, Default, PartialEq, FileType)]
    struct Look {
        size: i64,
        #[file(advanced)]
        depth: i64,
    }

    #[derive(Clone, Debug, Default, PartialEq, FileType)]
    struct Sound {
        volume: i64,
        /// The size of what is kept.
        buffer: i64,
    }

    #[derive(Clone, Debug, Default, PartialEq, FileType)]
    struct Settings {
        start: bool,
        look: Look,
        sound: Sound,
        #[file(advanced)]
        expert: Sound,
    }

    const PATHS: [&str; 7] = [
        "start",
        "look.size",
        "look.depth",
        "sound.volume",
        "sound.buffer",
        "expert.volume",
        "expert.buffer",
    ];

    fn open(options: impl Into<Options>, cx: &mut TestAppContext) -> (Page, Entity<SettingsView>) {
        let controls = Controls::new().row("sound", "token", "Token", |_, _| Button::new("token"));
        let options = options.into();
        open_view(&Settings::default(), (1000., 1500.), controls, options, cx)
    }

    fn with(layout: Layout, search: SearchStyle) -> Options {
        Options {
            layout,
            search: Some(search),
            ..Options::default()
        }
    }

    fn layouts() -> [Layout; 4] {
        let pages = |depth| Layout::Pages { depth };
        [
            Layout::Scroll,
            pages(Depth::Section),
            pages(Depth::Subsection),
            Layout::Tabs,
        ]
    }

    fn shown(page: &Page, cx: &mut TestAppContext) -> Vec<&'static str> {
        let mut paths = PATHS.to_vec();
        paths.retain(|path| page.has(&format!("setting:{path}"), cx));
        paths
    }

    fn search(page: &Page, text: &str, cx: &mut TestAppContext) {
        page.type_into("Search settings", text, cx);
        page.settle(cx);
    }

    #[gpui_kit::test]
    fn a_search_leaves_what_it_finds_in_every_layout(cx: &mut TestAppContext) {
        for layout in layouts() {
            let is_scroll = matches!(layout, Layout::Scroll);
            let (page, view) = open(with(layout, SearchStyle::Filter), cx);
            let before = shown(&page, cx);
            assert_eq!(before.contains(&"look.size"), is_scroll);
            // The page that was open has none of it.
            search(&page, "volume", cx);
            let found = shown(&page, cx);
            assert_eq!(found.first(), Some(&"sound.volume"));
            assert_eq!(found.len(), if is_scroll { 2 } else { 1 });
            let at = view.read_with(cx, |view, _| view.current().to_owned());
            assert_eq!(at, "sound");
            page.press("escape", cx);
            page.settle(cx);
            assert_eq!(shown(&page, cx), before);
        }
    }

    #[gpui_kit::test]
    fn a_search_finds_an_apps_row_and_says_when_it_finds_nothing(cx: &mut TestAppContext) {
        let (page, _) = open(Preset::Desktop, cx);
        search(&page, "token", cx);
        assert!(page.has("row:sound:token", cx) && shown(&page, cx).is_empty());
        search(&page, "volume", cx);
        assert!(!page.has("row:sound:token", cx));
        search(&page, "nothing", cx);
        assert!(page.shows("No setting matches", cx));
        page.click("settings:clear-search", cx);
        page.settle(cx);
        assert!(shown(&page, cx).contains(&"start"));
    }

    #[gpui_kit::test]
    fn results_are_one_list_whose_links_go_there(cx: &mut TestAppContext) {
        let layout = Layout::Pages {
            depth: Depth::Section,
        };
        let (page, view) = open(with(layout, SearchStyle::Results), cx);
        assert!(!page.has("place:start", cx));
        search(&page, "size", cx);
        assert_eq!(
            shown(&page, cx),
            ["look.size", "sound.buffer", "expert.buffer"]
        );
        assert!(page.shows("Advanced", cx), "the row says so");
        let top = |id: &str, cx: &mut TestAppContext| {
            let id = gpui_kit::ElementId::Name(id.to_owned().into());
            page.update(cx, |window, _| window.find(id).bounds().top())
        };
        // The one with it in its title is the best.
        assert!(top("setting:look.size", cx) < top("setting:sound.buffer", cx));
        page.click("place:sound.buffer", cx);
        page.settle(cx);
        assert_eq!(shown(&page, cx), ["sound.volume", "sound.buffer"]);
        let at = view.read_with(cx, |view, _| view.current().to_owned());
        assert_eq!(at, "sound");
    }

    #[gpui_kit::test]
    fn search_first_has_everything_in_one_list(cx: &mut TestAppContext) {
        let (page, _) = open(with(Layout::Scroll, SearchStyle::First), cx);
        assert_eq!(
            shown(&page, cx),
            ["start", "look.size", "sound.volume", "sound.buffer"]
        );
        assert!(page.has("place:start", cx) && page.has("place:row:sound:token", cx));
        assert!(!page.has("section:look", cx));
        search(&page, "look", cx);
        assert_eq!(shown(&page, cx), ["look.size", "look.depth"]);
    }

    #[gpui_kit::test]
    fn the_keys_search_go_to_the_first_and_clear(cx: &mut TestAppContext) {
        let (page, _) = open(Preset::Desktop, cx);
        // From inside another input.
        page.click_label("Volume", cx);
        page.press("ctrl-f", cx);
        page.update(cx, |window, cx| window.input("buffer", cx));
        page.settle(cx);
        assert_eq!(shown(&page, cx), ["sound.buffer", "expert.buffer"]);
        page.press("enter", cx);
        page.settle(cx);
        // Now in the control.
        page.press("ctrl-a", cx);
        page.update(cx, |window, cx| window.input("7", cx));
        assert_eq!(page.get("sound.buffer", cx), Some(Value::Int(7)));
        page.press("escape", cx);
        page.settle(cx);
        assert!(shown(&page, cx).contains(&"start"));
    }

    #[gpui_kit::test]
    fn the_advanced_switch_counts_what_it_hides(cx: &mut TestAppContext) {
        let (page, view) = open(Preset::Desktop, cx);
        let label = |cx: &mut TestAppContext| {
            page.update(cx, |window, _| {
                let switch = window.find("settings:advanced");
                switch.label().map(str::to_owned)
            })
        };
        assert_eq!(
            shown(&page, cx),
            ["start", "look.size", "sound.volume", "sound.buffer"]
        );
        page.form.update(cx, |form, cx| {
            form.set(&key_path("look.depth"), Value::Int(3), cx);
        });
        assert_eq!(label(cx).as_deref(), Some("Advanced (1 changed)"));
        page.click("settings:advanced", cx);
        assert_eq!(shown(&page, cx), PATHS);
        assert_eq!(label(cx).as_deref(), Some("Advanced"));
        assert!(view.read_with(cx, |view, _| view.advanced()));
    }

    #[gpui_kit::test]
    fn a_narrow_window_leaves_room_to_search(cx: &mut TestAppContext) {
        let look = Look::default();
        let size = (480., 600.);
        let (page, _) = open_view(&look, size, Controls::new(), Preset::Desktop, cx);
        page.update(cx, |window, _| {
            let input = window.find_by_label("Search settings").bounds();
            assert!(input.size.width >= window.rem_size() * 12.);
            let switches = ["settings:only-changed", "settings:advanced"];
            let [changed, advanced] = switches.map(|id| window.find(id).bounds());
            assert!(changed.top() >= input.bottom() && changed.top() == advanced.top());
        });
    }

    #[gpui_kit::test]
    fn the_switches_are_at_the_right_without_a_search_too(cx: &mut TestAppContext) {
        let right = |search, cx: &mut TestAppContext| {
            let options = Options {
                search,
                ..Options::from(Preset::Desktop)
            };
            let (page, _) = open(options, cx);
            page.update(cx, |window, _| {
                window.find("settings:advanced").bounds().right()
            })
        };
        assert_eq!(right(None, cx), right(Some(SearchStyle::Filter), cx));
    }

    #[gpui_kit::test]
    fn without_advanced_settings_there_is_no_switch(cx: &mut TestAppContext) {
        let options = Options::from(Preset::Desktop);
        let (page, _) = open_view(
            &Sound::default(),
            (1000., 600.),
            Controls::new(),
            options,
            cx,
        );
        assert!(page.has("settings:only-changed", cx));
        assert!(!page.has("settings:advanced", cx));
    }

    #[gpui_kit::test]
    fn a_reset_row_stays_until_the_switch_is_flipped(cx: &mut TestAppContext) {
        let (page, _) = open(Preset::Desktop, cx);
        page.click("settings:only-changed", cx);
        assert!(page.shows("Everything is at its default", cx));
        page.click("settings:only-changed", cx);

        page.click("control:start", cx);
        page.click("settings:only-changed", cx);
        page.settle(cx);
        assert_eq!(shown(&page, cx), ["start"]);
        assert!(!page.has("row:sound:token", cx));
        page.click("reset:start", cx);
        assert_eq!(shown(&page, cx), ["start"]);
        page.click("settings:only-changed", cx);
        page.click("settings:only-changed", cx);
        assert!(page.shows("Everything is at its default", cx));
    }

    #[gpui_kit::test]
    fn a_reset_row_goes_with_its_page(cx: &mut TestAppContext) {
        let (page, view) = open(Preset::Pages, cx);
        for path in ["look.size", "sound.volume"] {
            let path = key_path(path);
            page.form
                .update(cx, |form, cx| form.set(&path, Value::Int(3), cx));
        }
        page.click("settings:only-changed", cx);
        page.settle(cx);
        assert_eq!(shown(&page, cx), ["look.size"]);
        page.click("reset:look.size", cx);
        assert_eq!(shown(&page, cx), ["look.size"]);
        page.update(cx, |window, cx| {
            view.update(cx, |view, cx| view.go_to("sound", window, cx));
        });
        page.settle(cx);
        assert_eq!(shown(&page, cx), ["sound.volume"]);
        assert!(!page.has("nav:look", cx));
        let is_there = view.read_with(cx, |view, _| view.current().to_owned());
        assert_eq!(is_there, "sound");
    }

    #[gpui_kit::test]
    fn a_filter_goes_with_its_switch(cx: &mut TestAppContext) {
        let (page, view) = open(Preset::Desktop, cx);
        page.click("settings:advanced", cx);
        page.click("settings:only-changed", cx);
        page.update(cx, |_, cx| {
            view.update(cx, |view, cx| view.set_options(Preset::Compact, cx));
        });
        page.settle(cx);
        let filters = view.read_with(cx, |view, _| (view.advanced(), view.only_changed()));
        assert_eq!(filters, (false, false));
        assert_eq!(shown(&page, cx), ["start"]);
    }

    #[gpui_kit::test]
    fn without_a_switch_advanced_ends_with_the_page_or_a_search(cx: &mut TestAppContext) {
        let (page, view) = open(Preset::Compact, cx);
        let advanced = |cx: &mut TestAppContext| view.read_with(cx, |view, _| view.advanced());
        let show = |path: &str, cx: &mut TestAppContext| {
            let path = key_path(path);
            page.update(cx, |window, cx| {
                view.update(cx, |view, cx| view.show(&path, window, cx));
            });
            page.settle(cx);
        };
        show("look.depth", cx);
        // Another one asked for, on the same page or not, is there too.
        show("expert.volume", cx);
        assert!(advanced(cx) && page.has("setting:expert.volume", cx));
        page.update(cx, |window, cx| {
            view.update(cx, |view, cx| view.go_to("look", window, cx));
        });
        page.settle(cx);
        assert!(!advanced(cx));
        assert_eq!(shown(&page, cx), ["look.size"]);
        show("look.depth", cx);
        search(&page, "size", cx);
        assert!(!advanced(cx));
    }

    #[gpui_kit::test]
    fn a_folded_heading_marks_a_hidden_setting_that_is_wrong(cx: &mut TestAppContext) {
        let options = Options {
            layout: Layout::Collapsible { open: Open::None },
            ..Options::default()
        };
        let (page, _) = open(options, cx);
        assert!(!page.has("mark:look", cx));
        page.form.update(cx, |form, cx| {
            form.set(&key_path("look.depth"), Value::Str("deep".into()), cx);
        });
        assert!(page.has("mark:look", cx));
    }

    /// Whatever hides a setting ends when the app asks for it.
    #[gpui_kit::test]
    fn showing_a_hidden_setting_brings_it_back(cx: &mut TestAppContext) {
        let (page, view) = open(Preset::Desktop, cx);
        search(&page, "start", cx);
        page.update(cx, |window, cx| {
            view.update(cx, |view, cx| {
                view.set_only_changed(true, cx);
                view.show(&key_path("expert.volume"), window, cx);
            });
        });
        page.settle(cx);
        assert_eq!(shown(&page, cx), PATHS);
    }
}
