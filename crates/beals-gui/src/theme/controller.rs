//! Which theme is in use: one of the app's own, one that is bundled with it, or one from a folder that is watched.

use std::path::{Path, PathBuf};
use std::rc::Rc;

use gpui_kit::component::highlighter::HighlightTheme;
use gpui_kit::component::{Theme, ThemeConfig, ThemeMode, ThemeRegistry};
use gpui_kit::{App, Global, Window};

use super::{KeyProblem, Keys, ThemeError, ThemeFile, keep_broken, parse, scan};

/// An app's colours, in the global that it draws with. An app that only uses the kit's has one without fields.
pub trait Palette: Global + Clone {
    /// Which keys of a theme file set which of them.
    const KEYS: Keys<Self>;

    /// The colours that a theme of this mode is put over.
    fn base(mode: ThemeMode) -> Self;

    /// Changes what this theme gave, such as a text that would be hard to read.
    fn adjust(&mut self, _theme: &ThemeFile) {}

    /// The global is these colours now, and the kit has loaded the theme. Puts them into the kit's own colours, with what
    /// the app sets whatever a theme says, such as its fonts: all in [`Theme::update`].
    fn apply(&self, cx: &mut App);
}

/// Which theme to use.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Choice {
    /// `None`: the system's.
    pub mode: Option<ThemeMode>,
    /// The names of the themes for the two modes.
    pub dark: String,
    pub light: String,
}

impl Choice {
    /// One theme, whatever the system's mode is. If there is none with this name, the app's own dark one stands in.
    #[must_use]
    pub fn only(name: impl Into<String>) -> Choice {
        let name = name.into();
        Choice {
            mode: Some(ThemeMode::Dark),
            dark: name.clone(),
            light: name,
        }
    }
}

/// How it went. A global: with `cx.observe_global::<Status>` an app hears of each change to it, to tell the user.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Status {
    /// The theme in use.
    pub name: String,
    pub mode: ThemeMode,
    /// The chosen one, if there is no theme with its name: [`Status::name`] stands in until there is.
    pub missing: Option<String>,
    /// Whether a folder has been read. Before, a missing theme may only not be there yet.
    pub is_scanned: bool,
    /// The files in the folder, and themes in them, that can't be used.
    pub files: Vec<ThemeError>,
    /// The keys of the theme in use that were skipped.
    pub skipped: Vec<KeyProblem>,
}

impl Global for Status {}

struct Controller {
    choice: Choice,
    preview: Option<Choice>,
    /// The system's mode.
    system: ThemeMode,
    /// Always there. The first of a mode stands in for one that isn't.
    own: Vec<ThemeFile>,
    bundled: Vec<ThemeFile>,
    folder: Option<PathBuf>,
    /// The folder's themes, once it was read. The kit's registry forgets what it can't read right now.
    files: Option<Vec<ThemeFile>>,
    errors: Vec<ThemeError>,
    /// The kit's theme as the app had set it up: what one that doesn't say gets.
    before: Theme,
    /// The kit's own, for a theme that it can't read. Kept, as a file marked `is_default` replaces them in its registry.
    defaults: [Rc<ThemeConfig>; 2],
    applied: Rc<ThemeConfig>,
    show: fn(&ThemeFile, &mut App) -> Vec<KeyProblem>,
}

impl Global for Controller {}

/// Applies the chosen theme, and again whenever the kit reloads its own. Called once, after `gpui_kit::init`: the kit's
/// colours would be on top otherwise. What a theme doesn't set, such as the fonts and the corners, is as the app has set it
/// in the kit's `Theme` by now.
///
/// `own` and `bundled` are the texts of theme files:
///
/// - The app's own stand in for a missing theme, and no file of the user's can have their names. One without `colors` is
///   [`Palette::base`] on the kit's default theme.
/// - A bundled one is replaced by one of that name in the folder. It is left out if it has the name of an app's own.
///
/// # Errors
///
/// If one of the texts isn't a theme file.
///
/// # Panics
///
/// If `own` has no theme.
pub fn start<P: Palette>(
    own: &[&str],
    bundled: &[&str],
    choice: Choice,
    cx: &mut App,
) -> Result<(), ThemeError> {
    let read = |texts: &[&str]| -> Result<Vec<ThemeFile>, ThemeError> {
        let files: Result<Vec<_>, _> = texts
            .iter()
            .map(|text| parse(text, Path::new("")))
            .collect();
        Ok(files?.concat())
    };
    let (mut own, mut bundled) = (read(own)?, read(bundled)?);
    assert!(!own.is_empty(), "the app has a theme of its own");
    for theme in own.iter_mut().filter(|theme| theme.colors.is_empty()) {
        // Else the kit takes its own colours only in part, and works out the rest.
        theme.config = None;
    }
    bundled.retain(|theme| named(&own, &theme.name).is_none());

    let registry = ThemeRegistry::global(cx);
    let defaults = [
        registry.default_dark_theme(),
        registry.default_light_theme(),
    ]
    .map(Rc::clone);
    let before = Theme::global(cx).clone();
    cx.set_global(Controller {
        choice,
        preview: None,
        system: cx.window_appearance().into(),
        own,
        bundled,
        folder: None,
        files: None,
        errors: Vec::new(),
        applied: match before.mode.is_dark() {
            true => before.dark_theme.clone(),
            false => before.light_theme.clone(),
        },
        before,
        defaults,
        show: |theme, cx| {
            let (mut palette, problems) = P::KEYS.resolve(&P::base(theme.mode), &theme.colors);
            palette.adjust(theme);
            cx.set_global(palette.clone());
            palette.apply(cx);
            problems
        },
    });
    // After the kit's own observer, which has then loaded its colours over ours.
    cx.observe_global::<ThemeRegistry>(|cx| {
        rescan(cx);
        apply(cx);
    })
    .detach();
    apply(cx);
    Ok(())
}

/// Changes the choice. Cheap if it is the same, so an app can call it at every change to its settings. During a preview, it
/// shows only after that.
pub fn select(choice: Choice, cx: &mut App) {
    if cx.global::<Controller>().choice != choice {
        change(|controller| controller.choice = choice, cx);
    }
}

/// Shows another choice while the user looks at it. `None` goes back to the one that is selected.
pub fn preview(choice: Option<Choice>, cx: &mut App) {
    if cx.global::<Controller>().preview != choice {
        change(|controller| controller.preview = choice, cx);
    }
}

/// Follows this window when the system changes between light and dark, for a [`Choice`] without a mode.
pub fn follow(window: &mut Window, cx: &mut App) {
    let take = |window: &mut Window, cx: &mut App| {
        let system = window.appearance().into();
        if cx.global::<Controller>().system != system {
            change(|controller| controller.system = system, cx);
        }
    };
    take(window, cx);
    window.observe_window_appearance(take).detach();
}

/// Uses the theme files in this folder too, and follows changes to them. It is made if it isn't there. Another folder
/// takes the place of the one before.
pub fn watch(folder: PathBuf, cx: &mut App) {
    let controller = cx.global_mut::<Controller>();
    if controller.folder.as_ref() == Some(&folder) {
        return;
    }
    controller.folder = Some(folder.clone());
    // Each reload, also the first, gets to the observer in `start`.
    if let Err(error) = ThemeRegistry::watch_dir(folder, cx, |_| {}) {
        tracing::warn!(%error, "the themes folder can't be watched");
    }
}

/// Every theme that can be chosen: the app's own in their order, then the others by name.
#[must_use]
pub fn themes(cx: &App) -> Vec<&ThemeFile> {
    let controller = cx.global::<Controller>();
    let files = controller.files.as_deref().unwrap_or_default();
    let bundled = controller.bundled.iter();
    let bundled = bundled.filter(|theme| named(files, &theme.name).is_none());
    let mut others: Vec<_> = bundled.chain(files).collect();
    others.sort_by_cached_key(|theme| (theme.name.to_lowercase(), theme.name.clone()));
    controller.own.iter().chain(others).collect()
}

fn named<'a>(themes: &'a [ThemeFile], name: &str) -> Option<&'a ThemeFile> {
    themes.iter().find(|theme| theme.name == name)
}

fn change(change: impl FnOnce(&mut Controller), cx: &mut App) {
    change(cx.global_mut::<Controller>());
    apply(cx);
}

fn rescan(cx: &mut App) {
    let controller = cx.global_mut::<Controller>();
    let Some(folder) = &controller.folder else {
        return;
    };
    let own: Vec<_> = controller.own.iter().map(|own| &*own.name).collect();
    let (themes, errors) = scan(folder, &own);
    let old = controller.files.take().unwrap_or_default();
    controller.files = Some(keep_broken(&old, themes, &errors));
    controller.errors = errors;
}

impl Controller {
    /// The theme to use, and the chosen name if that isn't there.
    fn pick(&self) -> (&ThemeFile, Option<&String>) {
        let choice = self.preview.as_ref().unwrap_or(&self.choice);
        let mode = choice.mode.unwrap_or(self.system);
        let name = match mode.is_dark() {
            true => &choice.dark,
            false => &choice.light,
        };
        let files = self.files.as_deref().unwrap_or_default();
        let mut from = [&self.own[..], files, &self.bundled].into_iter();
        if let Some(theme) = from.find_map(|themes| named(themes, name)) {
            return (theme, None);
        }
        let same = self.own.iter().find(|own| own.mode == mode);
        (same.unwrap_or(&self.own[0]), Some(name))
    }
}

fn apply(cx: &mut App) {
    let controller = cx.global::<Controller>();
    let (theme, missing) = controller.pick();
    let [dark, light] = &controller.defaults;
    let default = if theme.mode.is_dark() { dark } else { light };
    let config = theme.config.as_ref().unwrap_or(default).clone();
    let (theme, missing, show) = (theme.clone(), missing.cloned(), controller.show);
    let last = std::mem::replace(&mut cx.global_mut::<Controller>().applied, config.clone());
    let before = cx.global::<Controller>().before.clone();
    Theme::update(cx, |theme| {
        // The kit leaves what a theme doesn't say as the last one had it.
        macro_rules! back {
            ($($field:ident),*) => {
                $(if last.$field.is_some() {
                    theme.$field = before.$field;
                })*
            };
        }
        back!(font_size, font_family, mono_font_family, mono_font_size);
        back!(radius, radius_lg, window_radius, shadow);
        if config.highlight.is_none() {
            theme.highlight_theme = match config.mode.is_dark() {
                true => HighlightTheme::default_dark(),
                false => HighlightTheme::default_light(),
            };
        }
        theme.apply_config(&config);
    });
    // Its own update, after the one that changed the mode: the kit can load the theme again at that one's end.
    let skipped = show(&theme, cx);

    let controller = cx.global::<Controller>();
    let status = Status {
        name: theme.name,
        mode: theme.mode,
        missing,
        is_scanned: controller.files.is_some(),
        files: controller.errors.clone(),
        skipped,
    };
    if cx.try_global::<Status>() != Some(&status) {
        cx.set_global(status);
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::fs;
    use std::rc::Rc;

    use gpui_kit::component::{ActiveTheme, try_parse_color};
    use gpui_kit::{Hsla, TestAppContext, px, size};
    use tempfile::TempDir;

    use super::*;
    use crate::testing::TestWindow;
    use crate::theme::Field;

    #[derive(Clone, Debug, PartialEq)]
    struct Colours {
        mode: ThemeMode,
        accent: Hsla,
        muted: Hsla,
    }

    impl Global for Colours {}

    const FIELDS: &[Field<Colours>] = &[("accent", |p| &mut p.accent), ("muted", |p| &mut p.muted)];

    impl Palette for Colours {
        const KEYS: Keys<Colours> = Keys {
            prefix: "app.",
            fields: FIELDS,
            slots: &[("accent", "primary.background")],
            follows: &[],
        };

        fn base(mode: ThemeMode) -> Colours {
            let accent = if mode.is_dark() { "#0000d0" } else { "#000010" };
            Colours {
                mode,
                accent: colour(accent),
                muted: colour("#808080"),
            }
        }

        fn adjust(&mut self, theme: &ThemeFile) {
            if theme.colors.contains_key("test.adjust") {
                self.muted = colour("#ffffff");
            }
        }

        fn apply(&self, cx: &mut App) {
            Theme::update(cx, |theme| {
                theme.colors.primary = self.accent;
                theme.mono_font_family = "Ours".into();
            });
        }
    }

    const OWN: &str = r##"{"themes": [
        {"name": "Night", "mode": "dark"},
        {"name": "Day", "mode": "light"}
    ]}"##;
    const BUNDLED: &str = r##"{"themes": [
        {"name": "Ayu", "mode": "dark", "shadow": false, "radius": 1, "font.family": "Ayu Sans",
         "colors": {"primary.background": "#00a000", "test.adjust": "#000"}},
        {"name": "Night", "mode": "light", "colors": {"app.accent": "#ff0000"}}
    ]}"##;
    /// `link` is a colour of the kit's that ours don't write.
    const MINE: &str = r##"{"themes": [
        {"name": "Mine", "mode": "light", "radius": 3, "mono_font.family": "Theirs",
         "colors": {"app.accent": "#000002", "link": "#010203"}},
        {"name": "another", "mode": "dark", "colors": {"app.acent": "#000003"}}
    ]}"##;

    fn colour(text: &str) -> Hsla {
        try_parse_color(text).unwrap()
    }

    fn start_with(choice: Choice, cx: &mut TestAppContext) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            Theme::update(cx, |theme| theme.radius = px(9.));
            start::<Colours>(&[OWN], &[BUNDLED], choice, cx).unwrap();
        });
    }

    /// With a folder that has [`MINE`], as if it were watched.
    fn start_in_folder(choice: Choice, cx: &mut TestAppContext) -> TempDir {
        let folder = tempfile::tempdir().unwrap();
        fs::write(folder.path().join("mine.json"), MINE).unwrap();
        start_with(choice, cx);
        cx.update(|cx| cx.global_mut::<Controller>().folder = Some(folder.path().to_owned()));
        reload(cx);
        folder
    }

    /// What a change in a watched folder does in the end: the registry's observers run, the kit's first.
    fn reload(cx: &mut TestAppContext) {
        cx.update(|cx| {
            ThemeRegistry::global_mut(cx);
        });
    }

    fn pick(name: &str, cx: &mut TestAppContext) {
        cx.update(|cx| select(Choice::only(name), cx));
    }

    /// The colours in use, which the kit has too.
    fn active(cx: &mut TestAppContext) -> Colours {
        cx.read(|cx| {
            let ours = cx.global::<Colours>().clone();
            let kit = cx.theme();
            assert_eq!((kit.mode, kit.primary), (ours.mode, ours.accent));
            assert_eq!(kit.tokens.primary.color, ours.accent);
            assert_eq!(kit.mono_font_family, "Ours");
            ours
        })
    }

    fn accent(cx: &mut TestAppContext) -> Hsla {
        active(cx).accent
    }

    fn status(cx: &mut TestAppContext) -> Status {
        cx.read(|cx| cx.global::<Status>().clone())
    }

    fn names(cx: &mut TestAppContext) -> Vec<String> {
        cx.read(|cx| themes(cx).iter().map(|theme| theme.name.clone()).collect())
    }

    #[gpui_kit::test]
    fn our_colours_stay_over_the_kits(cx: &mut TestAppContext) {
        let _folder = start_in_folder(Choice::only("Night"), cx);
        assert_eq!(accent(cx), colour("#0000d0"));
        for name in ["Mine", "Ayu", "Night", "Mine"] {
            pick(name, cx);
            let before = active(cx);
            // The kit loads its own over them.
            reload(cx);
            assert_eq!(active(cx), before, "{name}");
        }
        assert_eq!(accent(cx), colour("#000002"));
        // From the file too, though the registry never had it.
        cx.read(|cx| assert_eq!(cx.theme().link, colour("#010203")));
    }

    #[gpui_kit::test]
    fn the_apps_own_come_first_and_keep_their_names(cx: &mut TestAppContext) {
        let folder = start_in_folder(Choice::only("Night"), cx);
        assert_eq!(names(cx), ["Night", "Day", "another", "Ayu", "Mine"]);
        // The bundled one with that name is left out, and so is the folder's.
        assert_eq!(active(cx).mode, ThemeMode::Dark);
        let night = BUNDLED.replace("Ayu", "Mine too");
        fs::write(folder.path().join("night.json"), night).unwrap();
        reload(cx);
        assert_eq!(accent(cx), colour("#0000d0"));
        assert!(status(cx).files[0].to_string().starts_with("night.json: "));
        assert!(names(cx).contains(&"Mine too".to_owned()));
    }

    #[gpui_kit::test]
    fn a_theme_in_the_folder_replaces_the_bundled_one(cx: &mut TestAppContext) {
        let folder = start_in_folder(Choice::only("Ayu"), cx);
        assert_eq!(accent(cx), colour("#00a000"));
        assert_eq!(active(cx).muted, colour("#ffffff"), "adjusted");
        let count = names(cx).len();
        let file = folder.path().join("ayu.json");
        fs::write(&file, MINE.replace("Mine", "Ayu").replace("another", "b")).unwrap();
        reload(cx);
        assert_eq!(accent(cx), colour("#000002"));
        assert_eq!(names(cx).len(), count + 1, "b, and Ayu once");
        fs::remove_file(file).unwrap();
        reload(cx);
        assert_eq!(accent(cx), colour("#00a000"));
    }

    #[gpui_kit::test]
    fn a_broken_file_keeps_its_themes_and_a_deleted_one_loses_them(cx: &mut TestAppContext) {
        let folder = start_in_folder(Choice::only("Mine"), cx);
        let mine = active(cx);
        let file = folder.path().join("mine.json");
        fs::write(&file, r#"{"themes":[{"name":"Mi"#).unwrap();
        // Twice: the second scan has only the kept ones to go on.
        for _ in 0..2 {
            reload(cx);
            assert_eq!(active(cx), mine);
            cx.read(|cx| assert_eq!(cx.theme().link, colour("#010203")));
            assert_eq!(status(cx).files.len(), 1);
            assert_eq!(status(cx).missing, None);
        }
        // Chosen while it is broken.
        pick("Night", cx);
        pick("Mine", cx);
        assert_eq!(active(cx), mine);

        fs::remove_file(&file).unwrap();
        reload(cx);
        assert_eq!(accent(cx), colour("#0000d0"));
        let gone = status(cx);
        assert_eq!(
            (&*gone.name, gone.missing.as_deref()),
            ("Night", Some("Mine"))
        );
        fs::write(&file, MINE).unwrap();
        reload(cx);
        assert_eq!(active(cx), mine);
    }

    #[gpui_kit::test]
    fn a_missing_theme_has_one_of_its_mode_in_its_place(cx: &mut TestAppContext) {
        let by_mode = |mode| Choice {
            mode: Some(mode),
            dark: "Gone".into(),
            light: "Gone too".into(),
        };
        start_with(by_mode(ThemeMode::Light), cx);
        let now = status(cx);
        assert_eq!(
            (&*now.name, now.missing.as_deref()),
            ("Day", Some("Gone too"))
        );
        assert!(!now.is_scanned, "it may still come");
        assert_eq!(accent(cx), colour("#000010"));
        cx.update(|cx| select(by_mode(ThemeMode::Dark), cx));
        assert_eq!(status(cx).name, "Night");
    }

    #[gpui_kit::test]
    fn a_theme_leaves_nothing_behind(cx: &mut TestAppContext) {
        let _folder = start_in_folder(Choice::only("Night"), cx);
        let kit = |cx: &mut TestAppContext| {
            cx.read(|cx| {
                let theme = cx.theme();
                (theme.radius, theme.shadow, theme.font_family.clone())
            })
        };
        let ours = kit(cx);
        assert_eq!((ours.0, ours.1), (px(9.), true));
        pick("Ayu", cx);
        assert_eq!(kit(cx), (px(1.), false, "Ayu Sans".into()));
        pick("Mine", cx);
        assert_eq!(kit(cx), (px(3.), true, ours.2.clone()));
        pick("Night", cx);
        assert_eq!(kit(cx), ours);
    }

    #[gpui_kit::test]
    fn an_own_theme_without_colours_is_the_kits_default(cx: &mut TestAppContext) {
        for name in ["Night", "Day"] {
            start_with(Choice::only(name), cx);
            cx.update(|cx| {
                let mut ours = Theme::global(cx).clone();
                let defaults = cx.global::<Controller>().defaults.clone();
                let [dark, light] = &defaults;
                let config = if ours.mode.is_dark() { dark } else { light };
                Theme::update(cx, |theme| theme.apply_config(config));
                let kits = Theme::global(cx).clone();
                ours.colors.primary = kits.primary;
                let [ours, kits] = [&ours, &kits].map(|theme| {
                    let colours = serde_json::to_value(theme.colors).unwrap();
                    colours.as_object().unwrap().clone()
                });
                for (key, colour) in &ours {
                    assert_eq!(Some(colour), kits.get(key), "{name}: {key}");
                }
            });
        }
    }

    #[gpui_kit::test]
    fn the_status_has_the_skipped_keys_and_tells_only_of_changes(cx: &mut TestAppContext) {
        let _folder = start_in_folder(Choice::only("Night"), cx);
        let heard = Rc::new(RefCell::new(0));
        let hears = heard.clone();
        cx.update(|cx| {
            cx.observe_global::<Status>(move |_| *hears.borrow_mut() += 1)
                .detach();
        });
        reload(cx);
        pick("Night", cx);
        assert_eq!(*heard.borrow(), 0);
        pick("another", cx);
        let skipped = status(cx).skipped;
        assert_eq!(skipped, [KeyProblem::Unknown("app.acent".into())]);
        assert_eq!(skipped[0].to_string(), "no colour is called app.acent");
        reload(cx);
        assert_eq!(*heard.borrow(), 1);
        let long = KeyProblem::Unknown("é".repeat(500)).to_string();
        assert!(long.chars().count() < 100);
    }

    #[gpui_kit::test]
    fn a_preview_hides_the_choice_until_it_ends(cx: &mut TestAppContext) {
        start_with(Choice::only("Night"), cx);
        cx.update(|cx| preview(Some(Choice::only("Ayu")), cx));
        assert_eq!(accent(cx), colour("#00a000"));
        pick("Day", cx);
        assert_eq!(accent(cx), colour("#00a000"));
        cx.update(|cx| preview(None, cx));
        assert_eq!(accent(cx), colour("#000010"));
    }

    #[gpui_kit::test]
    fn only_a_choice_without_a_mode_follows_the_system(cx: &mut TestAppContext) {
        let by_mode = |mode| Choice {
            mode,
            dark: "Night".into(),
            light: "Day".into(),
        };
        start_with(by_mode(None), cx);
        let (window, _) = TestWindow::open(size(px(100.), px(100.)), cx, |window, cx| {
            follow(window, cx);
            gpui_kit::AppContext::new(cx, |_| gpui_kit::Empty)
        });
        // The test's system is light.
        assert_eq!(status(cx).name, "Day");
        window.update(cx, |_, cx| change(|c| c.system = ThemeMode::Dark, cx));
        assert_eq!(status(cx).name, "Night");
        cx.update(|cx| select(by_mode(Some(ThemeMode::Light)), cx));
        assert_eq!(status(cx).name, "Day");
    }

    /// Through the kit's own watcher, which wakes the app from a thread of its own.
    #[gpui_kit::test]
    fn a_watched_folder_is_made_and_read(cx: &mut TestAppContext) {
        cx.executor().allow_parking();
        start_with(Choice::only("Mine"), cx);
        let parent = tempfile::tempdir().unwrap();
        let folder = parent.path().join("themes");
        cx.update(|cx| watch(folder.clone(), cx));
        cx.run_until_parked();
        assert!(folder.is_dir());
        assert!(status(cx).is_scanned);
        assert_eq!(status(cx).missing.as_deref(), Some("Mine"));

        let other = parent.path().join("other");
        fs::create_dir(&other).unwrap();
        fs::write(other.join("mine.json"), MINE).unwrap();
        cx.update(|cx| watch(other, cx));
        cx.run_until_parked();
        assert_eq!(accent(cx), colour("#000002"));
    }

    #[gpui_kit::test]
    fn a_broken_text_of_the_apps_own_is_an_error(cx: &mut TestAppContext) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            let result = start::<Colours>(&["{"], &[], Choice::only("Night"), cx);
            assert_eq!(result.unwrap_err().line, Some(1));
        });
    }
}
