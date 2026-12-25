//! What the app tells the store about its files.

use std::path::{Path, PathBuf};

use beals_config::{ConfigFile, Value};
use beals_files::{BackupFolder, BackupRules, Places};

use crate::files::{Kind, empty, first_problem};

/// Which files there are, and where.
pub struct Rules {
    /// The app's name in the names of temporary files: the one that its `RealFs` has.
    pub app: &'static str,
    /// The config folder.
    pub folder: PathBuf,
    /// Whether [`Store::open`](crate::Store::open) makes the config folder if it is missing. `false` for one that the
    /// user chose: its path may be mistyped, or its drive not there.
    pub makes_folder: bool,
    /// The folder for backups. It's made with the first one.
    pub backups: PathBuf,
    /// The files that always have a value. They're used together: while one of them has an error or can't be read, all
    /// of them keep the values they had. An edit writes them after the folders' files, in this order, and an undo
    /// before, so a file comes after what it names.
    pub files: Vec<NamedFile>,
    pub folders: Vec<FileFolder>,
}

/// A file that always has a value, such as `settings.toml`: the type's defaults if it isn't there.
pub struct NamedFile {
    pub(crate) name: String,
    /// `None`: in the config folder.
    path: Option<PathBuf>,
    pub(crate) is_private: bool,
    pub(crate) kind: Kind,
    pub(crate) default: Value,
}

impl NamedFile {
    /// `name` is its name in the config folder and ends in `.toml`.
    ///
    /// # Panics
    ///
    /// If an empty file isn't a valid `T`, because it has a required key: it would have no value without a file.
    #[must_use]
    pub fn of<T: ConfigFile>(name: &str) -> NamedFile {
        let default = empty::<T>().unwrap_or_else(|problems| {
            panic!(
                "an empty `{name}` can't be read: {}",
                first_problem(&problems)
            )
        });
        NamedFile {
            name: name.to_owned(),
            path: None,
            is_private: false,
            kind: Kind::of::<T>(),
            default,
        }
    }

    /// It is at `path`, and not in the config folder. Its name stays what it is called.
    #[must_use]
    pub fn at(self, path: PathBuf) -> NamedFile {
        NamedFile {
            path: Some(path),
            ..self
        }
    }

    /// Only the user can read it, and it is never backed up: for passwords and tokens.
    #[must_use]
    pub fn private(self) -> NamedFile {
        NamedFile {
            is_private: true,
            ..self
        }
    }
}

/// A folder in the config folder in which each `.toml` file is one thing, such as `profiles`.
pub struct FileFolder {
    pub(crate) name: String,
    pub(crate) is_valid: fn(&str) -> bool,
    pub(crate) kind: Kind,
}

impl FileFolder {
    /// `is_valid` says whether a file name, without `.toml`, is one of the app's. It must refuse the empty name and any
    /// with a path separator or a dot.
    #[must_use]
    pub fn of<T: ConfigFile>(name: &str, is_valid: fn(&str) -> bool) -> FileFolder {
        FileFolder {
            name: name.to_owned(),
            is_valid,
            kind: Kind::of::<T>(),
        }
    }

    /// The name in [`Files`](crate::Files) of the file called `file`, if it's one of the app's.
    pub(crate) fn name_of(&self, file: &str) -> Option<String> {
        let is_ours = file.strip_suffix(".toml").is_some_and(self.is_valid);
        is_ours.then(|| format!("{}/{file}", self.name))
    }
}

impl Rules {
    /// What [`open`](crate::open) has to watch.
    #[must_use]
    pub fn places(&self) -> Places {
        Places {
            app: self.app,
            files: self.files.iter().map(|file| self.path_of(file)).collect(),
            folders: (self.folders.iter())
                .map(|folder| self.folder.join(&folder.name))
                .collect(),
        }
    }

    pub(crate) fn path_of(&self, file: &NamedFile) -> PathBuf {
        let path = file.path.clone();
        path.unwrap_or_else(|| self.folder.join(&file.name))
    }

    /// The folder that has the file called `name`, if that can be a file of its.
    pub(crate) fn folder_of(&self, name: &str) -> Option<&FileFolder> {
        self.folders.iter().find(|folder| {
            let file = name.strip_prefix(&folder.name);
            let file = file.and_then(|file| file.strip_prefix('/'));
            file.is_some_and(|file| folder.name_of(file).is_some())
        })
    }

    pub(crate) fn backup_rules(&self) -> BackupRules {
        let named = |is_private: bool| {
            let files = self
                .files
                .iter()
                .filter(move |f| f.is_private == is_private);
            files.map(|file| file.name.clone()).collect()
        };
        BackupRules {
            files: named(false),
            folders: (self.folders.iter())
                .map(|folder| BackupFolder {
                    name: folder.name.clone(),
                    valid: folder.is_valid,
                })
                .collect(),
            never: named(true),
        }
    }

    /// Every folder that the store writes in.
    pub(crate) fn written_folders(&self) -> Vec<PathBuf> {
        let places = self.places();
        let parents = places.files.iter().filter_map(|path| path.parent());
        let mut folders: Vec<PathBuf> = parents.map(Path::to_path_buf).collect();
        folders.extend(places.folders);
        folders.extend([self.folder.clone(), self.backups.clone()]);
        folders.sort();
        folders.dedup();
        folders
    }
}
