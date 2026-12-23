//! A window with every layout and control, to look at what no test can:
//! `cargo run -p beals-gui --example gallery --all-features`. With `-- --shots <folder>` it draws pictures instead.

#[cfg(not(target_os = "macos"))]
mod sample;
#[cfg(not(target_os = "macos"))]
mod shots;

/// The crate is empty on macOS.
#[cfg(target_os = "macos")]
fn main() {}

#[cfg(not(target_os = "macos"))]
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args_os().skip(1);
    match (args.next(), args.next()) {
        (Some(flag), Some(folder)) if flag == "--shots" => shots::run(folder.as_ref()),
        (Some(flag), None) if flag == "--shots" => Err("usage: gallery --shots <folder>".into()),
        _ => window::run(),
    }
}

#[cfg(not(target_os = "macos"))]
mod window {
    use std::error::Error;
    use std::fs;

    use beals_gui::settings::{
        self, Depth, FileStore, Form, Layout, Open, Options, Preset, SearchStyle, SettingsView,
    };
    use gpui_kit::component::button::Button;
    use gpui_kit::component::{
        ActiveTheme, Selectable, Side, Sizable, Theme, ThemeMode, h_flex, v_flex,
    };
    use gpui_kit::{
        AppContext, Bounds, Context, Div, Entity, IntoElement, ParentElement, Render, SharedString,
        Styled, Window, WindowBounds, WindowOptions, div, px, size,
    };

    use super::sample::{START, Sample, controls};

    struct Gallery {
        view: Entity<SettingsView>,
        /// Where the file is that the view edits.
        file: SharedString,
    }

    pub fn run() -> Result<(), Box<dyn Error>> {
        // Stays until the app ends, so that the file can be looked at.
        let folder = tempfile::tempdir()?;
        let path = folder.path().join("settings.toml");
        fs::write(&path, START)?;
        let file = SharedString::from(path.display().to_string());
        let store = FileStore::<Sample>::open("beals-gui-gallery", path)?;

        gpui_kit::application()
            .with_assets(gpui_kit::assets::Assets)
            .run(move |cx| {
                gpui_kit::init(cx);
                settings::init(cx);
                let form = cx.new(|_| Form::new(store));
                let bounds = Bounds::centered(None, size(px(1200.), px(860.)), cx);
                let options = WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(bounds)),
                    window_min_size: Some(size(px(480.), px(360.))),
                    ..WindowOptions::default()
                };
                gpui_kit::open_window(options, cx, move |window, cx| {
                    let view = cx.new(|cx| {
                        SettingsView::new(&form, controls(), Preset::Desktop, window, cx)
                    });
                    cx.new(|_| Gallery { view, file })
                })
                .detach();
            });
        Ok(())
    }

    fn name(layout: &Layout) -> &'static str {
        match layout {
            Layout::Scroll => "Scroll",
            Layout::Pages {
                depth: Depth::Section,
            } => "Pages",
            Layout::Pages {
                depth: Depth::Subsection,
            } => "Pages by subsection",
            Layout::Tabs => "Tabs",
            Layout::Collapsible { open: Open::First } => "Folds, first open",
            Layout::Collapsible { open: Open::All } => "Folds, all open",
            Layout::Collapsible { open: Open::None } => "Folds, none open",
            Layout::Collapsible { open: Open::One } => "Folds, one at a time",
            Layout::DrillDown => "Drill down",
            Layout::Custom(_) => "Custom",
        }
    }

    /// A row of buttons at the top.
    fn line(title: &'static str, buttons: impl IntoIterator<Item = Button>) -> Div {
        h_flex()
            .flex_wrap()
            .gap_1()
            .child(div().w_16().text_sm().child(title))
            .children(buttons)
    }

    impl Gallery {
        /// A button that changes the view's options.
        fn option(
            &self,
            row: &str,
            name: &'static str,
            on: bool,
            change: impl Fn(&mut Options) + 'static,
            cx: &mut Context<Self>,
        ) -> Button {
            Button::new(SharedString::from(format!("{row}:{name}")))
                .label(name)
                .small()
                .selected(on)
                .on_click(cx.listener(move |gallery, _, _, cx| {
                    gallery.view.update(cx, |view, cx| {
                        let mut options = view.options().clone();
                        change(&mut options);
                        view.set_options(options, cx);
                    });
                    cx.notify();
                }))
        }
    }

    impl Render for Gallery {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let now = self.view.read(cx).options().clone();
            let layouts = [
                Layout::Scroll,
                Layout::Pages {
                    depth: Depth::Section,
                },
                Layout::Pages {
                    depth: Depth::Subsection,
                },
                Layout::Tabs,
                Layout::Collapsible { open: Open::First },
                Layout::Collapsible { open: Open::All },
                Layout::Collapsible { open: Open::None },
                Layout::Collapsible { open: Open::One },
                Layout::DrillDown,
            ];
            let presets = [
                ("Desktop", Preset::Desktop),
                ("Pages", Preset::Pages),
                ("Compact", Preset::Compact),
                ("Live", Preset::Live),
            ];
            let sides = [("Left", Side::Left), ("Right", Side::Right)];
            let searches = [
                ("Filter", SearchStyle::Filter),
                ("Results", SearchStyle::Results),
                ("First", SearchStyle::First),
            ];
            let themes = [("Light", ThemeMode::Light), ("Dark", ThemeMode::Dark)];
            let themes = themes.map(|(name, mode)| {
                Button::new(name)
                    .label(name)
                    .small()
                    .selected(cx.theme().mode == mode)
                    .on_click(move |_, window, cx| Theme::change(mode, Some(window), cx))
            });

            let top = v_flex()
                .flex_none()
                .p_2()
                .gap_1()
                .border_b_1()
                .border_color(cx.theme().border)
                .child(line(
                    "Layout",
                    layouts.map(|layout| {
                        let label = name(&layout);
                        let on = label == name(&now.layout);
                        let change = move |options: &mut Options| options.layout = layout.clone();
                        self.option("layout", label, on, change, cx)
                    }),
                ))
                .child(line(
                    "Preset",
                    presets.map(|(label, preset)| {
                        let change = move |options: &mut Options| *options = preset.into();
                        self.option("preset", label, false, change, cx)
                    }),
                ))
                .child(line(
                    "List",
                    sides.map(|(label, side)| {
                        let change = move |options: &mut Options| options.sidebar = side;
                        self.option("side", label, now.sidebar == side, change, cx)
                    }),
                ))
                .child(line(
                    "Search",
                    searches.map(|(label, style)| {
                        let on = now.search == Some(style);
                        let change = move |options: &mut Options| options.search = Some(style);
                        self.option("search", label, on, change, cx)
                    }),
                ))
                .child(line("Theme", themes))
                .child(div().text_sm().child(format!("The file: {}", self.file)));

            v_flex()
                .size_full()
                .child(top)
                .child(div().flex_1().min_h_0().w_full().child(self.view.clone()))
        }
    }
}
