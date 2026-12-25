//! Reads gpui-kit theme files: `*.json` directly in a themes folder.
//! The kit's registry loads the same files but drops an app's own keys.

use std::fmt;
use std::io;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use gpui_kit::component::{ThemeConfig, ThemeMode};
use serde::Deserialize;
use serde_json::{Map, Value};

/// One theme read from a file.
#[derive(Clone, Debug)]
pub struct ThemeFile {
    /// The theme's display name.
    pub name: String,
    /// Whether the theme is light or dark.
    pub mode: ThemeMode,
    /// Raw colour entries from the file, including app-specific keys.
    pub colors: Map<String, Value>,
    /// The file the theme was read from.
    pub path: PathBuf,
    /// The kit's own reading of it. `None` if it can't.
    pub(super) config: Option<Rc<ThemeConfig>>,
}

/// A file (or a theme in it) that could not be used.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ThemeError {
    /// The file that failed to load or had an invalid theme, or the folder if that can't be listed.
    pub path: PathBuf,
    /// The 1-based line number of a parse error, if known.
    pub line: Option<usize>,
    /// A plain description of the failure.
    pub message: String,
    /// The file or folder gave no themes at all: it couldn't be read or parsed.
    unread: bool,
}

/// The file's name, the line and what is wrong.
impl fmt::Display for ThemeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let name = self.path.file_name().unwrap_or(self.path.as_os_str());
        write!(f, "{}", name.display())?;
        if let Some(line) = self.line {
            write!(f, ", line {line}")?;
        }
        write!(f, ": {}", self.message)
    }
}

impl std::error::Error for ThemeError {}

#[derive(Deserialize)]
struct RawSet<T> {
    themes: Vec<T>,
}

#[derive(Deserialize)]
struct RawTheme {
    name: String,
    mode: ThemeMode,
    #[serde(default)]
    colors: Map<String, Value>,
}

/// Parses every theme in `text`, attributing them to `path`.
///
/// # Errors
///
/// Returns a [`ThemeError`] with the failing line when `text` is not valid theme-set JSON.
pub fn parse(text: &str, path: &Path) -> Result<Vec<ThemeFile>, ThemeError> {
    let error = |e: serde_json::Error| ThemeError {
        path: path.to_path_buf(),
        line: Some(e.line()),
        message: e.to_string(),
        unread: true,
    };
    let set: RawSet<RawTheme> = serde_json::from_str(text).map_err(error)?;
    let kits: RawSet<Value> = serde_json::from_str(text).map_err(error)?;
    let themes = set.themes.into_iter().zip(kits.themes);
    let themes = themes.map(|(theme, kits)| ThemeFile {
        name: theme.name,
        mode: theme.mode,
        colors: theme.colors,
        path: path.to_path_buf(),
        config: serde_json::from_value(kits).ok().map(Rc::new),
    });
    Ok(themes.collect())
}

/// Reads every `*.json` file directly in `dir`, in sorted path order.
/// A missing folder gives two empty lists. One that can't be listed is an error with its own path.
///
/// Names in `taken`, `"Default Dark"`, `"Default Light"`, and names used before are
/// reported as errors. Files that cannot be read are reported with no line number.
#[must_use]
pub fn scan(dir: &Path, taken: &[&str]) -> (Vec<ThemeFile>, Vec<ThemeError>) {
    let mut themes: Vec<ThemeFile> = Vec::new();
    let mut errors = Vec::new();
    let listed = std::fs::read_dir(dir).and_then(|entries| {
        entries
            .map(|e| Ok(e?.path()))
            .collect::<io::Result<Vec<_>>>()
    });
    let mut paths = match listed {
        Ok(paths) => paths,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return (themes, errors),
        Err(e) => {
            errors.push(ThemeError {
                path: dir.to_path_buf(),
                line: None,
                message: e.to_string(),
                unread: true,
            });
            return (themes, errors);
        }
    };
    paths.retain(|p| p.is_file() && p.extension().is_some_and(|e| e == "json"));
    paths.sort();
    for path in paths {
        let text = match std::fs::read_to_string(&path) {
            Ok(text) => text,
            Err(e) => {
                errors.push(ThemeError {
                    path,
                    line: None,
                    message: e.to_string(),
                    unread: true,
                });
                continue;
            }
        };
        let set = match parse(&text, &path) {
            Ok(set) => set,
            Err(err) => {
                errors.push(err);
                continue;
            }
        };
        for theme in set {
            let name = &theme.name;
            let problem = if taken.contains(&name.as_str())
                || ["Default Dark", "Default Light"].contains(&name.as_str())
            {
                Some(format!("theme \"{name}\" uses a built-in name; rename it"))
            } else {
                themes.iter().find(|t| t.name == *name).map(|first| {
                    let first = first.path.display();
                    format!("theme \"{name}\" is already defined in {first}")
                })
            };
            match problem {
                Some(message) => errors.push(ThemeError {
                    path: path.clone(),
                    line: None,
                    message,
                    unread: false,
                }),
                None => themes.push(theme),
            }
        }
    }
    (themes, errors)
}

/// Returns `themes`, followed by clones of entries in `old` whose file or folder `errors` says couldn't be read or
/// parsed, unless `themes` already has an entry with the same path or name.
///
/// Keeps themes from a file that temporarily cannot be read (such as one being saved), while
/// dropping deleted files and themes replaced by a newer read of the same file or name.
#[must_use]
pub fn keep_broken(
    old: &[ThemeFile],
    mut themes: Vec<ThemeFile>,
    errors: &[ThemeError],
) -> Vec<ThemeFile> {
    // Filter against the incoming `themes` before extending so multiple old themes from the same
    // broken file are all kept.
    let kept: Vec<ThemeFile> = old
        .iter()
        .filter(|item| {
            let is_in =
                |e: &ThemeError| e.path == item.path || Some(&*e.path) == item.path.parent();
            errors.iter().any(|e| e.unread && is_in(e))
                && !themes
                    .iter()
                    .any(|t| t.path == item.path || t.name == item.name)
        })
        .cloned()
        .collect();
    themes.extend(kept);
    themes
}

#[cfg(test)]
mod tests {
    use gpui_kit::component::ThemeMode;
    use tempfile::tempdir;

    use super::{ThemeError, ThemeFile, keep_broken, scan};

    fn names(themes: &[ThemeFile]) -> Vec<&str> {
        themes.iter().map(|t| t.name.as_str()).collect()
    }

    fn error_files(errors: &[ThemeError]) -> Vec<&str> {
        errors
            .iter()
            .map(|e| e.path.file_name().unwrap().to_str().unwrap())
            .collect()
    }

    #[test]
    fn scan_reads_all_themes_in_order_and_ignores_other_files() {
        let dir = tempdir().unwrap();
        std::fs::write(
            dir.path().join("a.json"),
            r##"{"themes":[
                {"name":"First","mode":"dark","colors":{"app.accent":"#010203"}},
                {"name":"Second","mode":"light"}
            ]}"##,
        )
        .unwrap();
        std::fs::write(
            dir.path().join("b.json"),
            r#"{"themes":[{"name":"Third","mode":"dark"}]}"#,
        )
        .unwrap();
        std::fs::write(dir.path().join("c.txt"), "not a theme").unwrap();
        std::fs::create_dir(dir.path().join("nested.json")).unwrap();
        std::fs::create_dir(dir.path().join("sub")).unwrap();
        std::fs::write(
            dir.path().join("sub/ignored.json"),
            r#"{"themes":[{"name":"Ignored","mode":"dark"}]}"#,
        )
        .unwrap();

        let (themes, errors) = scan(dir.path(), &[]);
        assert!(errors.is_empty());
        assert_eq!(names(&themes), ["First", "Second", "Third"]);
        assert!(themes[0].path.ends_with("a.json"));
        assert_eq!(themes[0].mode, ThemeMode::Dark);
        assert_eq!(
            themes[0].colors.get("app.accent").and_then(|v| v.as_str()),
            Some("#010203")
        );
        assert_eq!(themes[1].mode, ThemeMode::Light);
        assert!(themes[2].path.ends_with("b.json"));
    }

    #[test]
    fn scan_rejects_taken_builtin_and_duplicate_names() {
        let dir = tempdir().unwrap();
        let one = |name: &str, mode: &str| {
            format!(r#"{{"themes":[{{"name":"{name}","mode":"{mode}"}}]}}"#)
        };
        for (file, name, mode) in [
            ("a", "Shared", "light"),
            ("b", "Shared", "dark"),
            ("c", "App Theme", "dark"),
            ("d", "Default Dark", "dark"),
            ("e", "Default Light", "light"),
        ] {
            std::fs::write(dir.path().join(format!("{file}.json")), one(name, mode)).unwrap();
        }

        let (themes, errors) = scan(dir.path(), &["App Theme"]);
        assert_eq!(names(&themes), ["Shared"]);
        assert!(themes[0].path.ends_with("a.json"));
        assert_eq!(themes[0].mode, ThemeMode::Light);
        assert_eq!(
            error_files(&errors),
            ["b.json", "c.json", "d.json", "e.json"]
        );
        assert!(errors[0].message.contains("a.json"));
        assert!(errors.iter().all(|e| e.line.is_none()));
    }

    #[test]
    fn scan_reports_broken_json_line_and_empty_file() {
        let dir = tempdir().unwrap();
        std::fs::write(dir.path().join("broken.json"), "{\n oops").unwrap();
        std::fs::write(dir.path().join("empty.json"), "").unwrap();

        let (themes, errors) = scan(dir.path(), &[]);
        assert!(themes.is_empty());
        assert_eq!(error_files(&errors), ["broken.json", "empty.json"]);
        assert_eq!(errors[0].line, Some(2));
        assert_eq!(errors[1].line, Some(1));
    }

    #[test]
    fn scan_missing_folder_gives_nothing() {
        let dir = tempdir().unwrap();
        let missing = dir.path().join("missing");
        let (themes, errors) = scan(&missing, &[]);
        assert!(themes.is_empty());
        assert!(errors.is_empty());
    }

    #[test]
    fn a_folder_that_cannot_be_read_is_an_error_and_keeps_its_themes() {
        let dir = tempdir().unwrap();
        let folder = dir.path().join("themes");
        std::fs::create_dir(&folder).unwrap();
        let one = r#"{"themes":[{"name":"One","mode":"dark"}]}"#;
        std::fs::write(folder.join("a.json"), one).unwrap();
        let (initial, _) = scan(&folder, &[]);

        std::fs::remove_dir_all(&folder).unwrap();
        // It can't be listed, for any user.
        std::fs::write(&folder, "").unwrap();
        let (themes, errors) = scan(&folder, &[]);
        assert_eq!(error_files(&errors), ["themes"]);
        assert_eq!(names(&keep_broken(&initial, themes, &errors)), ["One"]);

        // One that is gone has none.
        std::fs::remove_file(&folder).unwrap();
        let (themes, errors) = scan(&folder, &[]);
        assert!(keep_broken(&initial, themes, &errors).is_empty());
    }

    #[test]
    fn keep_broken_keeps_broken_file_themes_and_drops_deleted() {
        let dir = tempdir().unwrap();
        let a = dir.path().join("a.json");
        let b = dir.path().join("b.json");
        std::fs::write(
            &a,
            r#"{"themes":[{"name":"One","mode":"dark"},{"name":"Two","mode":"light"}]}"#,
        )
        .unwrap();
        std::fs::write(&b, r#"{"themes":[{"name":"Three","mode":"dark"}]}"#).unwrap();

        let (initial, errors) = scan(dir.path(), &[]);
        assert!(errors.is_empty());
        assert_eq!(names(&initial), ["One", "Two", "Three"]);

        std::fs::write(&a, r#"{"themes":[{"name":"O"#).unwrap();
        std::fs::remove_file(&b).unwrap();

        let mut current = initial;
        // Twice: the second scan has only the kept themes to go on.
        for _ in 0..2 {
            let (themes, errors) = scan(dir.path(), &[]);
            assert_eq!(error_files(&errors), ["a.json"]);
            current = keep_broken(&current, themes, &errors);
            assert_eq!(names(&current), ["One", "Two"]);
        }
    }

    #[test]
    fn keep_broken_drops_the_old_name_of_a_theme_renamed_to_a_used_one() {
        let dir = tempdir().unwrap();
        let b = dir.path().join("b.json");
        let one = |name: &str| format!(r#"{{"themes":[{{"name":"{name}","mode":"dark"}}]}}"#);
        std::fs::write(dir.path().join("a.json"), one("One")).unwrap();
        std::fs::write(&b, one("Two")).unwrap();
        let (initial, errors) = scan(dir.path(), &[]);
        assert!(errors.is_empty());

        std::fs::write(&b, one("One")).unwrap();
        let (themes, errors) = scan(dir.path(), &[]);
        assert_eq!(error_files(&errors), ["b.json"]);
        assert_eq!(names(&keep_broken(&initial, themes, &errors)), ["One"]);
    }

    #[test]
    fn keep_broken_drops_renamed_theme_when_file_has_another_error() {
        let dir = tempdir().unwrap();
        let a = dir.path().join("a.json");
        std::fs::write(&a, r#"{"themes":[{"name":"Original","mode":"dark"}]}"#).unwrap();

        let (initial, errors) = scan(dir.path(), &[]);
        assert!(errors.is_empty());
        assert_eq!(names(&initial), ["Original"]);

        std::fs::write(
            &a,
            r#"{"themes":[{"name":"Renamed","mode":"dark"},{"name":"Default Dark","mode":"dark"}]}"#,
        )
        .unwrap();
        let (themes, errors) = scan(dir.path(), &[]);
        assert_eq!(error_files(&errors), ["a.json"]);
        let merged = keep_broken(&initial, themes, &errors);
        assert_eq!(names(&merged), ["Renamed"]);
    }
}
