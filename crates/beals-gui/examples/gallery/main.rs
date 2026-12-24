//! A window with every layout and control, to look at what no test can:
//! `cargo run -p beals-gui --example gallery --all-features`. With `-- --shots <folder>` it draws pictures instead, and with
//! `-- <folder>` its settings file is there and stays.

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
        (folder, _) => window::run(folder.map(Into::into)),
    }
}

#[cfg(not(target_os = "macos"))]
mod window {
    use std::error::Error;
    use std::fs;
    use std::path::PathBuf;

    use beals_gui::settings::{
        self, Depth, FileStore, Form, Layout, Open, Options, Preset, SearchStyle, SettingsView,
    };
    use gpui_kit::component::button::{Button, ButtonVariants};
    use gpui_kit::component::dialog::{DialogAction, DialogClose, DialogFooter};
    use gpui_kit::component::{
        ActiveTheme, Selectable, Side, Sizable, Theme, ThemeMode, WindowExt, h_flex, v_flex,
    };
    use gpui_kit::{
        App, AppContext, Bounds, Context, Div, Entity, IntoElement, ParentElement, Render,
        SharedString, Styled, Window, WindowBounds, WindowOptions, div, px, size,
    };

    use super::sample::{START, Sample, controls};

    struct Gallery {
        view: Entity<SettingsView>,
        /// Where the file is that the view edits.
        file: SharedString,
    }

    /// Without a folder, the file is in one that goes when the app ends.
    pub fn run(folder: Option<PathBuf>) -> Result<(), Box<dyn Error>> {
        let temporary = tempfile::tempdir()?;
        let folder = folder.unwrap_or_else(|| temporary.path().to_owned());
        let path = folder.join("settings.toml");
        if !path.exists() {
            fs::write(&path, START)?;
        }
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
                    ask_before_closing(&form, window, cx);
                    let view = cx.new(|cx| {
                        SettingsView::new(&form, controls(), Preset::Desktop, window, cx)
                    });
                    cx.new(|_| Gallery { view, file })
                })
                .detach();
            });
        Ok(())
    }

    /// With unsaved input, the window stays open until the user says what to do with it.
    fn ask_before_closing(form: &Entity<Form>, window: &Window, cx: &App) {
        let form = form.clone();
        window.on_window_should_close(cx, move |window, cx| {
            if !form.read(cx).is_dirty() {
                return true;
            }
            // Asked again, the question that is there will do.
            if !window.has_active_dialog(cx) {
                ask(&form, window, cx);
            }
            false
        });
    }

    fn ask(form: &Entity<Form>, window: &mut Window, cx: &mut App) {
        let form = form.clone();
        window.open_alert_dialog(cx, move |alert, _, _| {
            let (saved, discarded) = (form.clone(), form.clone());
            let discard = Button::new("discard and close")
                .label("Discard and close")
                .on_click(move |_, window, cx| {
                    discarded.update(cx, Form::discard);
                    close(window);
                });
            let save = Button::new("save and close")
                .primary()
                .label("Save and close");
            alert
                .title("Save your changes?")
                .description("Some of what you changed isn't saved.")
                .footer(
                    DialogFooter::new()
                        .child(DialogClose::new().trigger(|button| button.label("Cancel")))
                        .child(discard)
                        .child(DialogAction::new().child(save)),
                )
                // From the save button, and from Enter if no button has the focus.
                .on_ok(move |_, window, cx| {
                    save_and_close(&saved, window, cx);
                    true
                })
        });
    }

    fn save_and_close(form: &Entity<Form>, window: &Window, cx: &mut App) {
        let saved = Form::save_and_wait(form, cx);
        window
            .spawn(cx, async move |cx| {
                // Else the window stays, and the bar at its bottom says why.
                if saved.await.is_ok() {
                    let _ = cx.update(|window, _| close(window));
                }
            })
            .detach();
    }

    /// Once a popup that the click closed is off the screen: on Wayland, GPUI panics if a window closes with one.
    fn close(window: &Window) {
        window.on_next_frame(|window, _| {
            window.on_next_frame(|window, _| window.remove_window());
        });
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
