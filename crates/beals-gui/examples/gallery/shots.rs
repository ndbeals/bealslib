//! Pictures of the gallery's settings, drawn without a window or a desktop:
//! `cargo run -p beals-gui --example gallery --all-features -- --shots <folder>`.
//! With the `widgets` feature also with `beals-widgets`, in each look of its gallery.

use std::error::Error;
use std::fs;
use std::path::Path;
use std::sync::Arc;

use beals_config::{Seg, Value};
use beals_gui::settings::{
    self, Controls, Depth, FileStore, Form, Layout, Open, Options, Preset, SearchStyle,
    SettingsView, key_path,
};
use gpui_kit::assets::Assets;
use gpui_kit::component::{Theme, ThemeMode};
use gpui_kit::test::TestWindowExt;
use gpui_kit::{
    App, AppContext, AssetSource, Entity, HeadlessAppContext, Window, base, platform, px, size,
};

use super::sample::{START, Sample, controls};

// Not all of the looks is used here.
#[cfg(feature = "widgets")]
#[allow(dead_code)]
#[path = "../../../beals-widgets/examples/looks/apps.rs"]
mod looks;

type Act = fn(&Entity<Form>, &Entity<SettingsView>, &mut Window, &mut App);

struct Shot {
    name: &'static str,
    size: (f32, f32),
    options: Options,
    /// What the user did before the picture.
    act: Option<Act>,
}

fn shots() -> Vec<Shot> {
    let shot = |name, size, options: Options| Shot {
        name,
        size,
        options,
        act: None,
    };
    let layout = |layout| Options {
        layout,
        ..Options::default()
    };
    let pages = |depth| layout(Layout::Pages { depth });
    let search = |style| Options {
        search: Some(style),
        ..Options::default()
    };
    vec![
        shot("desktop", (1200., 860.), Preset::Desktop.into()),
        shot("everything", (1000., 3600.), Preset::Desktop.into()),
        Shot {
            act: Some(|_, view, window, cx| {
                view.update(cx, |view, cx| view.go_to("look", window, cx));
            }),
            ..shot("page-beside", (1200., 860.), pages(Depth::Section))
        },
        Shot {
            act: Some(|_, view, window, cx| {
                view.update(cx, |view, cx| view.go_to("group:Profiles", window, cx));
            }),
            ..shot("page-list", (1200., 860.), pages(Depth::Section))
        },
        Shot {
            act: Some(|form, view, window, cx| {
                form.update(cx, |form, cx| {
                    let mut weight = key_path("profiles");
                    let rule = [Seg::Index(0), Seg::Key("rules".into()), Seg::Index(0)];
                    weight.0.extend(rule);
                    weight.0.push(Seg::Key("weight".into()));
                    form.set(&weight, Value::Int(99), cx);
                });
                view.update(cx, |view, cx| view.go_to("group:Profiles", window, cx));
            }),
            ..shot("list-problem", (1200., 860.), pages(Depth::Section))
        },
        Shot {
            act: Some(|form, view, window, cx| {
                form.update(cx, |form, cx| {
                    form.set(&key_path("general.delay"), Value::Int(9000), cx);
                });
                view.update(cx, |view, cx| view.go_to("general", window, cx));
            }),
            ..shot("problem", (1000., 860.), pages(Depth::Section))
        },
        Shot {
            act: Some(|form, _, _, cx| {
                form.update(cx, |form, cx| {
                    form.set(
                        &key_path("general.start_with_system"),
                        Value::Bool(false),
                        cx,
                    );
                });
            }),
            ..shot("unsaved", (1000., 600.), Preset::Desktop.into())
        },
        shot("tabs", (720., 600.), Preset::Compact.into()),
        shot(
            "folds",
            (900., 860.),
            layout(Layout::Collapsible { open: Open::First }),
        ),
        shot(
            "folds-closed",
            (900., 600.),
            layout(Layout::Collapsible { open: Open::None }),
        ),
        shot("drill-down", (640., 720.), layout(Layout::DrillDown)),
        Shot {
            act: Some(|_, view, window, cx| {
                view.update(cx, |view, cx| view.go_to("look.text", window, cx));
            }),
            ..shot("drill-down-inside", (640., 720.), layout(Layout::DrillDown))
        },
        Shot {
            act: Some(|_, view, window, cx| {
                view.update(cx, |view, cx| view.set_query("na", window, cx));
            }),
            ..shot("results", (900., 860.), search(SearchStyle::Results))
        },
        Shot {
            act: Some(|_, view, window, cx| {
                view.update(cx, |view, cx| view.set_query("zzz", window, cx));
            }),
            ..shot("nothing", (900., 500.), Preset::Desktop.into())
        },
        shot("narrow", (480., 860.), Preset::Desktop.into()),
        Shot {
            act: Some(|_, view, window, cx| {
                view.update(cx, |view, cx| view.go_to("group:Profiles", window, cx));
            }),
            ..shot("narrow-list", (480., 700.), layout(Layout::DrillDown))
        },
    ]
}

/// A picture of each in light and in dark, as `<name>-<mode>.png`, and with the widgets as
/// `<name>-<look>-<mode>.png`.
pub fn run(folder: &Path) -> Result<(), Box<dyn Error>> {
    fs::create_dir_all(folder)?;
    for (mode, suffix) in [(ThemeMode::Light, "light"), (ThemeMode::Dark, "dark")] {
        for shot in shots() {
            let file = folder.join(format!("{}-{suffix}.png", shot.name));
            let kit = |cx: &mut App| {
                Theme::change(mode, None, cx);
                controls()
            };
            draw(shot, Arc::new(Assets), kit, &file)?;
        }
    }
    #[cfg(feature = "widgets")]
    widgets(folder)?;
    Ok(())
}

#[cfg(feature = "widgets")]
fn widgets(folder: &Path) -> Result<(), Box<dyn Error>> {
    use gpui_kit::component::ActiveTheme;

    for (look, mode, suffix) in looks::PICTURES {
        // Every control in a narrow window, without the list beside it: `narrow` has only the top of the page.
        let narrow = Shot {
            name: "narrow-everything",
            size: (480., 3600.),
            options: Options {
                layout: Layout::Collapsible { open: Open::All },
                ..Options::default()
            },
            act: None,
        };
        for shot in shots().into_iter().chain([narrow]) {
            let file = folder.join(format!("{}-{suffix}.png", shot.name));
            let dressed = |cx: &mut App| {
                looks::init(cx);
                // Without the apps' checkouts, the pictures have the system's fonts.
                looks::load_fonts(cx);
                let theme = cx.theme();
                let fonts = [theme.font_family.clone(), theme.mono_font_family.clone()];
                looks::apply(look, mode, &fonts, cx);
                controls().with_widgets()
            };
            draw(shot, Arc::new(looks::Icons), dressed, &file)?;
        }
    }
    Ok(())
}

/// `dress` sets the theme before the window opens, and says how the controls are drawn.
fn draw(
    shot: Shot,
    assets: Arc<dyn AssetSource>,
    dress: impl FnOnce(&mut App) -> Controls,
    to: &Path,
) -> Result<(), Box<dyn Error>> {
    let folder = tempfile::tempdir()?;
    let path = folder.path().join("settings.toml");
    fs::write(&path, START)?;
    let store = FileStore::<Sample>::open("beals-gui-shots", path)?;

    let mut cx = HeadlessAppContext::with_platform(
        platform::current_text_system(),
        assets,
        platform::current_headless_renderer,
    );
    let (form, controls) = cx.update(|cx| {
        gpui_kit::init(cx);
        settings::init(cx);
        // Else a picture can catch a control halfway through its animation.
        cx.set_reduce_motion(true);
        let controls = dress(cx);
        (cx.new(|_| Form::new(store)), controls)
    });
    let (width, height) = shot.size;
    let mut view = None;
    let window = cx.open_window(size(px(width), px(height)), |window, cx| {
        let settings =
            cx.new(|cx| SettingsView::new(&form, controls, shot.options.clone(), window, cx));
        view = Some(settings.clone());
        cx.new(|cx| base::Root::new(settings, window, cx))
    })?;
    let view = view.expect("the window has built it");
    // Some parts are only as wide as they should be in the frame after the one that measured them.
    let settle = |cx: &mut HeadlessAppContext| -> Result<(), Box<dyn Error>> {
        for _ in 0..4 {
            cx.update_window(window.into(), |_, window, cx| {
                window.render_frame(cx);
                window.simulate_next_frame(cx);
            })?;
            cx.run_until_parked();
        }
        Ok(())
    };
    settle(&mut cx)?;
    if let Some(act) = shot.act {
        cx.update_window(window.into(), |_, window, cx| act(&form, &view, window, cx))?;
        settle(&mut cx)?;
    }
    cx.capture_screenshot(window.into())?.save(to)?;
    Ok(())
}
