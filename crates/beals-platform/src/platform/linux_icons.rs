//! Icons on Linux: from the app's .desktop file and the icon theme (the freedesktop.org Desktop Entry and Icon
//! Theme specifications). It only reads files.

use std::collections::{HashMap, HashSet};
use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use resvg::tiny_skia::{FilterQuality, Pixmap, PixmapPaint, Transform};
use resvg::usvg;

use crate::{Icon, Unsupported, WindowId};

/// The theme that every other one falls back on.
const LAST_THEME: &str = "hicolor";

/// A file of `key=value` lines in `[groups]`.
type Groups<'a> = HashMap<&'a str, HashMap<&'a str, &'a str>>;

fn parse(text: &str) -> Groups<'_> {
    let mut groups = Groups::new();
    let mut group = "";
    for line in text.lines().map(str::trim) {
        if let Some(name) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
            group = name;
        } else if let Some((key, value)) = line.split_once('=')
            && !line.starts_with('#')
        {
            let group = groups.entry(group).or_default();
            group.entry(key.trim_end()).or_insert(value.trim_start());
        }
    }
    groups
}

/// The value of one key of a file.
fn read_value(file: &Path, group: &str, key: &str) -> Option<String> {
    let text = fs::read_to_string(file).ok()?;
    let value = parse(&text).get(group)?.get(key)?.to_string();
    (!value.is_empty()).then_some(value)
}

/// What a .desktop file says about its app.
#[derive(Default)]
struct App {
    icon: String,
    exec: String,
    window_class: String,
    /// Uninstalled, as far as this user is concerned.
    hidden: bool,
}

impl App {
    fn read(file: &Path) -> Option<App> {
        let text = fs::read_to_string(file).ok()?;
        let groups = parse(&text);
        let entry = groups.get("Desktop Entry")?;
        let get = |key| entry.get(key).copied().unwrap_or_default().to_owned();
        Some(App {
            icon: get("Icon"),
            exec: get("Exec"),
            window_class: get("StartupWMClass"),
            hidden: get("Hidden") == "true",
        })
    }

    /// Whether it starts the program with this file name, and nothing in particular in it: a launcher's
    /// games and an interpreter's scripts have icons of their own.
    fn starts(&self, name: &str) -> bool {
        let exec = self.exec.trim_start();
        let (program, rest) = match exec.strip_prefix('"') {
            Some(quoted) => quoted.split_once('"').unwrap_or((quoted, "")),
            None => exec.split_once(' ').unwrap_or((exec, "")),
        };
        Path::new(program).file_name() == Some(name.as_ref())
            && rest
                .split_whitespace()
                .all(|arg| arg.starts_with(['%', '-']))
    }
}

/// Where apps and icons are.
struct Places {
    /// The data folders, the user's first.
    data: Vec<PathBuf>,
    /// The icon themes to look in, before `LAST_THEME`.
    themes: Vec<String>,
}

impl Places {
    fn new(env: impl Fn(&str) -> Option<OsString>) -> Places {
        // The specification has relative paths ignored.
        let folder = |name: &str, under_home: &str| {
            let set = env(name).map(PathBuf::from).filter(|p| p.is_absolute());
            set.or_else(|| Some(PathBuf::from(env("HOME")?).join(under_home)))
        };
        let dirs = env("XDG_DATA_DIRS").filter(|dirs| !dirs.is_empty());
        let dirs = dirs.unwrap_or_else(|| "/usr/local/share:/usr/share".into());
        let dirs = std::env::split_paths(&dirs).filter(|dir| dir.is_absolute());
        let mut themes = vec![];
        if let Some(config) = folder("XDG_CONFIG_HOME", ".config") {
            let gtk = config.join("gtk-3.0/settings.ini");
            themes.extend(read_value(&config.join("kdeglobals"), "Icons", "Theme"));
            themes.extend(read_value(&gtk, "Settings", "gtk-icon-theme-name"));
        }
        // What KDE and GTK use if nobody chose one.
        themes.extend(["breeze", "Adwaita"].map(String::from));
        Places {
            data: folder("XDG_DATA_HOME", ".local/share")
                .into_iter()
                .chain(dirs)
                .collect(),
            themes,
        }
    }

    /// The app whose .desktop file has this name, or else one whose windows are said to have it.
    fn app(&self, id: &str) -> Option<App> {
        // Another program chose it.
        if id.is_empty() || id.contains('/') {
            return None;
        }
        let file = format!("applications/{id}.desktop");
        let named = self
            .data
            .iter()
            .find_map(|data| App::read(&data.join(&file)));
        if let Some(app) = named {
            return (!app.hidden).then_some(app);
        }
        let mut apps = self.apps();
        let at = apps
            .iter()
            .position(|(_, app)| app.window_class == id)
            .or_else(|| {
                apps.iter()
                    .position(|(name, _)| name.eq_ignore_ascii_case(id))
            })?;
        Some(apps.swap_remove(at).1)
    }

    /// All apps with their ids, in the ids' order.
    fn apps(&self) -> Vec<(String, App)> {
        let (mut seen, mut apps) = (HashSet::new(), vec![]);
        for data in &self.data {
            // shortcut: not the folders in it, which few apps still use.
            let files = fs::read_dir(data.join("applications"))
                .into_iter()
                .flatten();
            for file in files.flatten().map(|file| file.path()) {
                let Some(id) = file.file_stem().and_then(|id| id.to_str()) else {
                    continue;
                };
                if file.extension() == Some("desktop".as_ref())
                    && seen.insert(id.to_owned())
                    && let Some(app) = App::read(&file)
                    && !app.hidden
                {
                    apps.push((id.to_owned(), app));
                }
            }
        }
        apps.sort_by(|(a, _), (b, _)| a.cmp(b));
        apps
    }

    fn app_icon(&self, id: &str, side: u16) -> Option<Icon> {
        self.icon(&self.app(id)?.icon, side)
    }

    fn exe_icon(&self, exe: &Path, side: u16) -> Option<Icon> {
        let name = exe.file_name()?.to_str()?;
        let mut apps = self.apps().into_iter();
        let (_, app) = apps.find(|(_, app)| app.starts(name))?;
        self.icon(&app.icon, side)
    }

    fn default_icon(&self, side: u16) -> Option<Icon> {
        self.icon("application-x-executable", side)
    }

    /// The icon that a .desktop file calls `name`.
    fn icon(&self, name: &str, side: u16) -> Option<Icon> {
        if name.is_empty() {
            return None;
        }
        if Path::new(name).is_absolute() {
            return picture(Path::new(name), side);
        }
        // Wrong, but it occurs.
        let suffix = [".png", ".svg", ".xpm"]
            .iter()
            .find_map(|end| name.strip_suffix(end));
        let name = suffix.unwrap_or(name);
        let themes = self.all_themes();
        let mut icons = themes.iter().map(|theme| self.themed(theme, name, side));
        let themed = icons.find_map(|icon| icon);
        themed.or_else(|| {
            let mut data = self.data.iter();
            data.find_map(|data| named(&data.join("pixmaps"), name, side))
        })
    }

    /// The themes, each followed by those it inherits.
    fn all_themes(&self) -> Vec<String> {
        let mut all: Vec<String> = vec![];
        let mut next: Vec<String> = self.themes.iter().rev().cloned().collect();
        while let Some(theme) = next.pop() {
            if theme == LAST_THEME || all.contains(&theme) {
                continue;
            }
            if let Some(index) = self.index(&theme) {
                let parents = parse(&index)
                    .get("Icon Theme")
                    .and_then(|theme| theme.get("Inherits").copied())
                    .unwrap_or_default()
                    .to_owned();
                next.extend(parents.split(',').rev().map(|p| p.trim().to_owned()));
                all.push(theme);
            }
        }
        all.push(LAST_THEME.into());
        all
    }

    fn index(&self, theme: &str) -> Option<String> {
        let file = |data: &PathBuf| data.join("icons").join(theme).join("index.theme");
        self.data
            .iter()
            .find_map(|data| fs::read_to_string(file(data)).ok())
    }

    /// The icon from the theme's folder with the nearest size that has one.
    fn themed(&self, theme: &str, name: &str, side: u16) -> Option<Icon> {
        let index = self.index(theme)?;
        let groups = parse(&index);
        let folders = groups.get("Icon Theme")?.get("Directories")?.split(',');
        let mut folders: Vec<_> = folders
            .map(str::trim)
            .filter_map(|folder| Some((distance(groups.get(folder)?, side.into())?, folder)))
            .collect();
        folders.sort_by_key(|(distance, _)| *distance);
        folders.iter().find_map(|(_, folder)| {
            let mut data = self.data.iter();
            data.find_map(|data| named(&data.join("icons").join(theme).join(folder), name, side))
        })
    }
}

/// How badly a theme's folder fits: a larger icon can be scaled down, so it comes before a smaller one.
fn distance(folder: &HashMap<&str, &str>, side: u32) -> Option<(bool, u32)> {
    let get = |key| folder.get(key).and_then(|value| value.parse::<u32>().ok());
    let size = get("Size")?;
    let (least, most) = match folder.get("Type").copied() {
        Some("Fixed") => (size, size),
        Some("Scalable") => (
            get("MinSize").unwrap_or(size),
            get("MaxSize").unwrap_or(size),
        ),
        _ => {
            let threshold = get("Threshold").unwrap_or(2);
            (
                size.saturating_sub(threshold),
                size.saturating_add(threshold),
            )
        }
    };
    let scale = get("Scale").unwrap_or(1);
    let (least, most) = (least.saturating_mul(scale), most.saturating_mul(scale));
    Some((
        most < side,
        least.saturating_sub(side).max(side.saturating_sub(most)),
    ))
}

/// The icon `name` in this folder.
fn named(folder: &Path, name: &str, side: u16) -> Option<Icon> {
    let mut files = ["png", "svg", "svgz"].iter();
    files.find_map(|ending| picture(&folder.join(format!("{name}.{ending}")), side))
}

/// Reads a picture and fits it into `side` pixels.
fn picture(file: &Path, side: u16) -> Option<Icon> {
    let data = fs::read(file).ok()?;
    let vector = matches!(file.extension()?.to_str()?, "svg" | "svgz");
    let pixmap = if vector {
        draw(&data, side)
    } else {
        scale_down(Pixmap::decode_png(&data).ok()?, side)
    }?;
    let bgra = pixmap.pixels().iter().flat_map(|pixel| {
        let c = pixel.demultiply();
        [c.blue(), c.green(), c.red(), c.alpha()]
    });
    Some(Icon {
        width: pixmap.width(),
        height: pixmap.height(),
        bgra: bgra.collect(),
    })
}

/// An empty picture of `side`, and how to fit one of `width` by `height` into its middle.
fn fit(side: u16, width: f32, height: f32) -> Option<(Pixmap, Transform)> {
    let to = f32::from(side);
    let scale = to / width.max(height);
    let (x, y) = ((to - width * scale) / 2.0, (to - height * scale) / 2.0);
    let empty = Pixmap::new(side.into(), side.into())?;
    Some((
        empty,
        Transform::from_scale(scale, scale).post_translate(x, y),
    ))
}

fn draw(svg: &[u8], side: u16) -> Option<Pixmap> {
    let tree = usvg::Tree::from_data(svg, &usvg::Options::default(), &usvg::Resolvers::default());
    let tree = tree.ok()?;
    let (mut picture, transform) = fit(side, tree.size().width(), tree.size().height())?;
    resvg::render(&tree, transform, &mut picture.as_mut());
    Some(picture)
}

fn scale_down(mut picture: Pixmap, side: u16) -> Option<Pixmap> {
    if side == 0 {
        return None;
    }
    let paint = PixmapPaint {
        quality: FilterQuality::Bilinear,
        ..PixmapPaint::default()
    };
    let limit = u32::from(side);
    // It mixes only 4 pixels, so in halves: a jump would skip pixels.
    while picture.width().min(picture.height()) >= limit * 2 {
        let mut half = Pixmap::new(picture.width() / 2, picture.height() / 2)?;
        half.draw_pixmap(
            0,
            0,
            picture.as_ref(),
            &paint,
            Transform::from_scale(0.5, 0.5),
            None,
        );
        picture = half;
    }
    if picture.width().max(picture.height()) <= limit {
        return Some(picture);
    }
    let (mut fitted, transform) = fit(side, picture.width() as f32, picture.height() as f32)?;
    fitted.draw_pixmap(0, 0, picture.as_ref(), &paint, transform, None);
    Some(fitted)
}

fn here() -> Places {
    Places::new(|name| std::env::var_os(name))
}

/// Wayland has no way to ask for another app's.
pub(crate) fn window_icon(_: WindowId, _: &mut Duration) -> Result<Option<Icon>, Unsupported> {
    Ok(None)
}

pub(crate) fn app_icon(id: &str, side: u16) -> Result<Option<Icon>, Unsupported> {
    Ok(here().app_icon(id, side))
}

pub(crate) fn exe_icon(exe: &Path, side: u16) -> Result<Option<Icon>, Unsupported> {
    Ok(here().exe_icon(exe, side))
}

pub(crate) fn default_icon(side: u16) -> Result<Option<Icon>, Unsupported> {
    Ok(here().default_icon(side))
}

#[cfg(test)]
mod tests {
    use resvg::tiny_skia;

    use super::*;

    /// Folders like a user's: `home` comes before `system`, and "mine" is the theme.
    struct Folders(tempfile::TempDir);

    impl Folders {
        fn new() -> Folders {
            let folders = Folders(tempfile::tempdir().unwrap());
            folders.write("system/icons/hicolor/index.theme", THEME);
            folders
        }

        fn write(&self, path: &str, content: impl AsRef<[u8]>) {
            let path = self.0.path().join(path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, content).unwrap();
        }

        /// A .desktop file of the system's.
        fn app(&self, id: &str, lines: &str) {
            let text = format!("[Desktop Entry]\nType=Application\n{lines}\n");
            self.write(&format!("system/applications/{id}.desktop"), text);
        }

        fn places(&self) -> Places {
            Places {
                data: ["home", "system"].map(|dir| self.0.path().join(dir)).into(),
                themes: vec!["mine".into()],
            }
        }
    }

    const THEME: &str = "[Icon Theme]\nDirectories=16/apps,48/apps,256/apps,any/apps\n\
        [16/apps]\nSize=16\nType=Fixed\n[48/apps]\nSize=48\nType=Fixed\n[256/apps]\nSize=256\nType=Fixed\n\
        [any/apps]\nSize=64\nMinSize=8\nMaxSize=512\nType=Scalable\n";
    const RED: [u8; 4] = [0, 0, 255, 255];
    const GREEN: [u8; 4] = [0, 255, 0, 255];
    const BLUE: [u8; 4] = [255, 0, 0, 255];

    /// A picture in one colour (blue, green, red, alpha).
    fn png(side: u32, [b, g, r, a]: [u8; 4]) -> Vec<u8> {
        let mut pixmap = Pixmap::new(side, side).unwrap();
        pixmap.fill(tiny_skia::Color::from_rgba8(r, g, b, a));
        pixmap.encode_png().unwrap()
    }

    const GREEN_SVG: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" width="10" height="10">
        <rect width="10" height="10" fill="#00ff00"/></svg>"##;

    /// The icon's side and the colour of its middle.
    fn look(icon: Option<Icon>) -> Option<(u32, [u8; 4])> {
        let icon = icon?;
        assert_eq!(icon.width, icon.height);
        assert_eq!(icon.bgra.len(), (icon.width * icon.height * 4) as usize);
        let middle = (icon.height / 2 * icon.width + icon.width / 2) as usize;
        Some((icon.width, icon.bgra.as_chunks::<4>().0[middle]))
    }

    #[test]
    fn an_app_has_the_icon_its_desktop_file_names() {
        let folders = Folders::new();
        folders.app("org.example.App", "Icon=example");
        folders.write("system/icons/hicolor/48/apps/example.png", png(48, RED));
        let places = folders.places();
        assert_eq!(
            look(places.app_icon("org.example.App", 48)),
            Some((48, RED))
        );
        assert_eq!(look(places.app_icon("org.example.Other", 48)), None);
    }

    #[test]
    fn the_nearest_size_is_scaled_down_but_never_up() {
        let folders = Folders::new();
        folders.app("app", "Icon=app");
        folders.write("system/icons/hicolor/16/apps/app.png", png(16, RED));
        folders.write("system/icons/hicolor/256/apps/app.png", png(256, BLUE));
        let places = folders.places();
        assert_eq!(look(places.app_icon("app", 16)), Some((16, RED)));
        assert_eq!(look(places.app_icon("app", 48)), Some((48, BLUE)));
        assert_eq!(look(places.app_icon("app", 512)), Some((256, BLUE)));
        assert_eq!(look(places.app_icon("app", 0)), None);
    }

    #[test]
    fn a_vector_icon_has_any_size() {
        let folders = Folders::new();
        folders.app("app", "Icon=app");
        folders.write("system/icons/hicolor/any/apps/app.svg", GREEN_SVG);
        let places = folders.places();
        for side in [20, 200] {
            assert_eq!(
                look(places.app_icon("app", side)),
                Some((side.into(), GREEN))
            );
        }
    }

    #[test]
    fn half_transparent_pixels_keep_their_colour() {
        let folders = Folders::new();
        folders.app("app", "Icon=app");
        folders.write(
            "system/icons/hicolor/48/apps/app.png",
            png(48, [0, 0, 255, 128]),
        );
        let icon = look(folders.places().app_icon("app", 48));
        assert_eq!(icon, Some((48, [0, 0, 255, 128])));
    }

    #[test]
    fn the_theme_comes_before_those_it_inherits_and_hicolor_is_last() {
        let folders = Folders::new();
        folders.app("app", "Icon=app");
        let icon = |theme: &str| format!("system/icons/{theme}/48/apps/app.png");
        folders.write(&icon("hicolor"), png(48, RED));
        let inherits = |parents: &str| THEME.replace("[16/", &format!("Inherits={parents}\n[16/"));
        folders.write("system/icons/mine/index.theme", inherits("hicolor,parent"));
        // A circle, as by mistake.
        folders.write("system/icons/parent/index.theme", inherits("mine"));
        let places = folders.places();
        assert_eq!(look(places.app_icon("app", 48)), Some((48, RED)));
        folders.write(&icon("parent"), png(48, GREEN));
        assert_eq!(look(places.app_icon("app", 48)), Some((48, GREEN)));
        // The user's part of a theme needs no index of its own.
        folders.write("home/icons/mine/48/apps/app.png", png(48, BLUE));
        assert_eq!(look(places.app_icon("app", 48)), Some((48, BLUE)));
    }

    #[test]
    fn an_icon_can_be_a_path_or_lie_in_pixmaps() {
        let folders = Folders::new();
        folders.write("opt/app.png", png(48, RED));
        folders.write("system/pixmaps/old.png", png(48, GREEN));
        let path = folders.0.path().join("opt/app.png");
        folders.app("path", &format!("Icon={}", path.display()));
        folders.app("old", "Icon=old.png");
        let places = folders.places();
        assert_eq!(look(places.app_icon("path", 48)), Some((48, RED)));
        assert_eq!(look(places.app_icon("old", 48)), Some((48, GREEN)));
    }

    #[test]
    fn a_broken_icon_gives_way_to_the_next() {
        let folders = Folders::new();
        folders.app("app", "Icon=app");
        folders.write("system/icons/hicolor/48/apps/app.png", "not a picture");
        folders.write("system/icons/hicolor/256/apps/app.png", png(256, BLUE));
        assert_eq!(look(folders.places().app_icon("app", 48)), Some((48, BLUE)));
    }

    #[test]
    fn an_app_is_also_found_by_its_window_class_or_in_other_case() {
        let folders = Folders::new();
        folders.write("system/pixmaps/red.png", png(48, RED));
        folders.app(
            "org.example.Editor",
            "Icon=red\nStartupWMClass=editor-window",
        );
        let places = folders.places();
        for id in ["editor-window", "org.example.editor"] {
            assert_eq!(look(places.app_icon(id, 48)), Some((48, RED)), "{id}");
        }
    }

    #[test]
    fn the_users_desktop_file_replaces_or_hides_the_systems() {
        let folders = Folders::new();
        folders.write("system/pixmaps/red.png", png(48, RED));
        folders.write("system/pixmaps/blue.png", png(48, BLUE));
        folders.app("app", "Icon=red\nExec=app");
        let users = "home/applications/app.desktop";
        folders.write(users, "[Desktop Entry]\nIcon=blue\nExec=app\n");
        let places = folders.places();
        let exe = Path::new("/usr/bin/app");
        assert_eq!(look(places.app_icon("app", 48)), Some((48, BLUE)));
        assert_eq!(look(places.exe_icon(exe, 48)), Some((48, BLUE)));
        folders.write(users, "[Desktop Entry]\nHidden=true\n");
        assert_eq!(look(places.app_icon("app", 48)), None);
        assert_eq!(look(places.exe_icon(exe, 48)), None);
    }

    /// Another program chooses its app id.
    #[test]
    fn an_app_id_is_never_a_path() {
        let folders = Folders::new();
        folders.write("system/pixmaps/red.png", png(48, RED));
        folders.write("system/evil.desktop", "[Desktop Entry]\nIcon=red\n");
        assert_eq!(look(folders.places().app_icon("../evil", 48)), None);
    }

    #[test]
    fn a_program_has_the_icon_of_the_app_that_starts_it() {
        let folders = Folders::new();
        folders.write("system/pixmaps/red.png", png(48, RED));
        folders.write("system/pixmaps/blue.png", png(48, BLUE));
        folders.app("a-game", "Icon=blue\nExec=launcher launch://game/7");
        folders.app("launcher", "Icon=red\nExec=/usr/bin/launcher --quiet %U");
        folders.app("spaces", "Icon=blue\nExec=\"/opt/My App/my app\" %f");
        // An action of an app isn't the app.
        folders.app("other", "Icon=blue\n[Desktop Action new]\nExec=tool");
        let places = folders.places();
        let icon = |exe: &str| look(places.exe_icon(Path::new(exe), 48));
        assert_eq!(icon("/usr/lib/launcher/launcher"), Some((48, RED)));
        assert_eq!(icon("/opt/My App/my app"), Some((48, BLUE)));
        assert_eq!(icon("/usr/bin/tool"), None);
        assert_eq!(icon("/"), None);
    }

    #[test]
    fn the_default_is_the_themes_icon_for_programs() {
        let folders = Folders::new();
        assert_eq!(look(folders.places().default_icon(48)), None);
        let path = "system/icons/hicolor/48/apps/application-x-executable.png";
        folders.write(path, png(48, RED));
        assert_eq!(look(folders.places().default_icon(48)), Some((48, RED)));
    }

    #[test]
    fn the_places_come_from_the_environment() {
        let folders = Folders::new();
        let home = folders.0.path().to_str().unwrap().to_owned();
        folders.write(".config/kdeglobals", "[Icons]\nTheme=from-kde\n");
        folders.write(
            ".config/gtk-3.0/settings.ini",
            "[Settings]\ngtk-icon-theme-name = from-gtk\n",
        );
        let get = |set: &[(&str, &str)]| {
            Places::new(|name| {
                let value = set.iter().find(|(key, _)| *key == name);
                value.map(|(_, value)| value.into())
            })
        };
        let places = get(&[("HOME", &home), ("XDG_DATA_DIRS", "/a:relative:/b")]);
        assert_eq!(places.themes, ["from-kde", "from-gtk", "breeze", "Adwaita"]);
        let users = folders.0.path().join(".local/share");
        assert_eq!(places.data, [users, "/a".into(), "/b".into()]);
        let places = get(&[("XDG_DATA_HOME", "/mine")]);
        let usual = ["/mine", "/usr/local/share", "/usr/share"].map(PathBuf::from);
        assert_eq!(places.data, usual);
        assert_eq!(places.themes, ["breeze", "Adwaita"]);
    }
}
