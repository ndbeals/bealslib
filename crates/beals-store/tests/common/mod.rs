//! A small app's files: settings, secrets in another folder, and a folder of profiles.
#![allow(dead_code, reason = "each test file uses a part of it")]

use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use beals_config::{ConfigFile, FileType};
use beals_files::{Fs, RealFs, TestFs};
use beals_store::{Edit, FileFolder, FileStatus, NamedFile, Rules, Store, StoreError};

pub const SETTINGS: &str = "settings.toml";
pub const SECRETS: &str = "secrets.toml";

#[derive(Clone, Debug, PartialEq, FileType)]
pub struct Settings {
    pub auto: bool,
    #[file(range = 1..=100)]
    pub keep: u32,
    pub pinned: String,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            auto: true,
            keep: 10,
            pinned: String::new(),
        }
    }
}

impl ConfigFile for Settings {
    const VERSION: Option<i64> = Some(1);
}

#[derive(Clone, Debug, Default, PartialEq, FileType)]
pub struct Secrets {
    pub password: String,
    pub login: String,
}

impl ConfigFile for Secrets {}

#[derive(Clone, Debug, Default, PartialEq, FileType)]
pub struct Profile {
    pub name: String,
    pub speed: u32,
    pub apps: Vec<String>,
}

impl ConfigFile for Profile {
    const VERSION: Option<i64> = Some(1);
}

pub fn is_id(name: &str) -> bool {
    beals_config::is_valid_id(&name.to_ascii_lowercase())
}

/// A made-up time: `secs` after some start.
pub fn at(secs: u64) -> SystemTime {
    UNIX_EPOCH + Duration::from_secs(1_796_048_701 + secs)
}

/// A profile's file with only a name.
pub fn profile_text(name: &str) -> String {
    format!("version = 1\nname = \"{name}\"\n")
}

/// The path of a file by its name in the store.
pub fn path_in(root: &Path, name: &str) -> PathBuf {
    let folder = if name == SECRETS { "data" } else { "config" };
    root.join(folder).join(name)
}

pub fn rules(root: &Path) -> Rules {
    Rules {
        app: "test",
        folder: root.join("config"),
        makes_folder: false,
        backups: root.join("data").join("backups"),
        files: vec![
            NamedFile::of::<Secrets>(SECRETS)
                .at(path_in(root, SECRETS))
                .private(),
            NamedFile::of::<Settings>(SETTINGS),
        ],
        folders: vec![FileFolder::of::<Profile>("profiles", is_id)],
    }
}

pub struct Env {
    pub tmp: tempfile::TempDir,
    pub fs: TestFs,
}

impl Env {
    pub fn new() -> Env {
        let env = Env {
            tmp: tempfile::tempdir().unwrap(),
            fs: TestFs::new(),
        };
        std::fs::create_dir_all(env.config()).unwrap();
        env
    }

    pub fn config(&self) -> PathBuf {
        self.tmp.path().join("config")
    }

    pub fn backups(&self) -> PathBuf {
        self.tmp.path().join("data").join("backups")
    }

    /// The path of a file by its name in the store.
    pub fn path(&self, name: &str) -> PathBuf {
        path_in(self.tmp.path(), name)
    }

    pub fn profile(&self, id: &str) -> PathBuf {
        self.path(&format!("profiles/{id}.toml"))
    }

    pub fn write(&self, path: &Path, text: &str) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }

    pub fn read(&self, path: &Path) -> String {
        std::fs::read_to_string(path).unwrap()
    }

    pub fn rules(&self) -> Rules {
        rules(self.tmp.path())
    }

    pub fn open(&self) -> Store<TestFs> {
        Store::open(self.fs.clone(), self.rules())
    }

    /// Every backup's name and text, sorted.
    pub fn backup_texts(&self) -> Vec<(String, String)> {
        let names = RealFs::new("test").list(&self.backups()).unwrap();
        let names = names.unwrap_or_default().into_iter();
        names
            .map(|name| {
                let text = self.read(&self.backups().join(&name));
                (name, text)
            })
            .collect()
    }
}

pub fn settings<F: Fs>(store: &Store<F>) -> Settings {
    store.files().get(SETTINGS).unwrap()
}

pub fn profile<F: Fs>(store: &Store<F>, id: &str) -> Option<Profile> {
    store.files().get(&format!("profiles/{id}.toml"))
}

pub fn name_of<F: Fs>(store: &Store<F>, id: &str) -> String {
    profile(store, id).unwrap().name
}

pub fn steps<F: Fs>(store: &Store<F>) -> usize {
    store.history().configs().count() / 2
}

pub fn file_status<F: Fs>(store: &Store<F>, name: &str) -> FileStatus {
    let mut files = store.status().files.into_iter();
    files.find(|file| file.name == name).unwrap()
}

pub fn edit_profile<F: Fs>(
    store: &mut Store<F>,
    id: &str,
    now: SystemTime,
    change: impl FnOnce(&mut Profile),
) -> Result<bool, StoreError> {
    let name = format!("profiles/{id}.toml");
    let change = move |files: &mut beals_store::Files| {
        let mut profile: Profile = files.get(&name).ok_or("no such profile")?;
        change(&mut profile);
        files.set(&name, &profile)
    };
    store.edit(&Edit::new("A change"), change, now)
}

pub fn rename<F: Fs>(
    store: &mut Store<F>,
    id: &str,
    name: &str,
    now: SystemTime,
) -> Result<bool, StoreError> {
    edit_profile(store, id, now, |profile| profile.name = name.to_owned())
}

pub fn edit_settings<F: Fs>(
    store: &mut Store<F>,
    now: SystemTime,
    change: impl FnOnce(&mut Settings),
) -> Result<bool, StoreError> {
    let change = |files: &mut beals_store::Files| {
        let mut settings: Settings = files.get(SETTINGS).unwrap();
        change(&mut settings);
        files.set(SETTINGS, &settings)
    };
    store.edit(&Edit::new("Settings"), change, now)
}
