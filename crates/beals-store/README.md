# beals-store

The config files of a daemon: several TOML files that people edit by hand while windows and commands change them too, with
one undo history. It puts [beals-config](https://github.com/ndbeals/bealslib/tree/main/crates/beals-config) (reading, patching and
merging text) and [beals-files](https://github.com/ndbeals/bealslib/tree/main/crates/beals-files) (safe writes, watching, backups,
history) together, as tavo and PCPanel-rs each did.

- **Hand edits are followed.** All of them that one look finds are one undo step. A file with an error keeps its last good value
  and is never written, and the status says what is wrong on which line.
- **A change is saved in all of its files or in none.** If one can't be written, the others are put back.
- **Nothing goes over a hand edit.** A file is replaced only if it still holds what was read. If somebody was quicker, the change is
  made again on top of theirs. Undo takes back only what its step changed.
- **What isn't there isn't always deleted:** a locked file, a folder that can't be listed and a drive that is gone delete nothing.

Works on Windows, Linux and macOS. Not on crates.io: use a git dependency with a tag.

## The store

`Rules` say which files there are. `Files` is the value of each of them by name. `NamedFile`s always have one: the type's defaults
if there's no file.

```rust
use std::time::SystemTime;

use beals_config::{ConfigFile, FileType};
use beals_files::RealFs;
use beals_store::{Edit, FileFolder, NamedFile, Rules, Store};

#[derive(Clone, Debug, Default, PartialEq, FileType)]
struct Settings {
    /// The profile that is always on.
    pinned: String,
}
impl ConfigFile for Settings {
    const VERSION: Option<i64> = Some(1);
}

#[derive(Clone, Debug, Default, PartialEq, FileType)]
struct Profile {
    name: String,
}
impl ConfigFile for Profile {
    const VERSION: Option<i64> = Some(1);
}

# fn main() -> Result<(), Box<dyn std::error::Error>> {
# let tmp = tempfile::tempdir()?;
# let (config, data) = (tmp.path().join("config"), tmp.path().join("data"));
let rules = Rules {
    app: "myapp",
    folder: config.clone(),
    makes_folder: true, // `false` for a folder that the user chose
    backups: data.join("backups"),
    files: vec![NamedFile::of::<Settings>("settings.toml")],
    // The last argument says which names, without `.toml`, are the app's.
    folders: vec![FileFolder::of::<Profile>("profiles", beals_config::is_valid_id)],
};
// As administrator in the user's folders: `RealFs::new("myapp").refusing_links(true)`.
let mut store = Store::open(RealFs::new("myapp"), rules);
let now = SystemTime::now();

// A file of the program's own making is no undo step.
store.create("profiles/default.toml", &Profile { name: "Default".into() }, now)?;

// One change of two files, and one undo step.
let pin = |files: &mut beals_store::Files| {
    files.set("profiles/game.toml", &Profile { name: "Game".into() })?;
    let mut settings: Settings = files.get("settings.toml").unwrap_or_default();
    settings.pinned = "game".into();
    files.set("settings.toml", &settings)
};
store.edit(&Edit::new("Pinned Game"), pin, now)?;
let names: Vec<String> = store.files().in_folder::<Profile>("profiles").map(|(id, _)| id.to_owned()).collect();
assert_eq!(names, ["default", "game"]);

// Somebody edits a file by hand. A `Task` finds that itself.
let settings = config.join("settings.toml");
std::fs::write(&settings, format!("{}# mine\n", std::fs::read_to_string(&settings)?))?;
std::fs::write(config.join("profiles/default.toml"), "version = 1\nname = \"Desk\"\n")?;
store.rescan();
assert_eq!(store.undo(now)?.unwrap().label, "Edited profiles/default.toml");
assert_eq!(store.undo(now)?.unwrap().label, "Pinned Game");
assert!(!config.join("profiles/game.toml").exists());
assert!(std::fs::read_to_string(&settings)?.contains("# mine"));
# Ok(())
# }
```

| | |
|---|---|
| `files`, `text`, `status`, `history`, `view` | what there is, and what is wrong with it. `files` gives the same `Arc` while no value changes |
| `edit` | a change, saved before it returns. `Edit::target` comes back with undo, for who made it. `StepKind::Merge` makes the saves of one drag one step, `StepKind::None` makes none |
| `undo`, `redo`, `skip` | a step that can't be undone stays, and `skip` drops it |
| `create` | a file that the program makes if it's missing. Until somebody changes it, undo treats it as missing |
| `backups`, `restore`, `set_backup_limits` | every file is backed up before a change (at most every ten minutes) and before it is deleted |
| `NamedFile::at`, `private` | for `secrets.toml`: in another folder, readable by the user only, never backed up |

The app's config is its own type, made from `Files` on each change. What isn't in a file (which device is connected, a mode for as
long as `FileStatus::is_loaded` says the settings weren't readable yet) goes in there, and so never gets into the history.

## The task

`open` and `Opened::run` give a `Task` that owns the store, or any type of the app's with a store in it (`Core`). It does the file
work off the async threads, one call at a time, follows the files, and gives each new view to a closure, which sends the parts to the
app's channels.

```rust
# use beals_config::{ConfigFile, FileType};
# use beals_files::RealFs;
use beals_store::{Edit, NamedFile, Rules, Store, open};
use tokio::sync::watch;

# #[derive(Clone, Debug, Default, PartialEq, FileType)]
# struct Settings { pinned: String }
# impl ConfigFile for Settings {}
# #[tokio::main(flavor = "current_thread")]
# async fn main() -> Result<(), Box<dyn std::error::Error>> {
# let tmp = tempfile::tempdir()?;
# let rules = Rules { app: "myapp", folder: tmp.path().join("config"), makes_folder: true, backups: tmp.path().join("b"),
#     files: vec![NamedFile::of::<Settings>("settings.toml")], folders: vec![] };
let (view, opened) = open(rules.places(), move || Store::open(RealFs::new("myapp"), rules)).await?;
let (config_out, config) = watch::channel(view.files);
let (task, end) = opened.run(move |view| {
    config_out.send_if_modified(|current| {
        let is_new = !std::sync::Arc::ptr_eq(current, &view.files);
        *current = view.files;
        is_new
    });
});

let pin = |files: &mut beals_store::Files| files.set("settings.toml", &Settings { pinned: "game".into() });
task.call(move |store| store.edit(&Edit::new("Pinned"), pin, std::time::SystemTime::now())).await??;
task.published().await;
assert_eq!(config.borrow().get::<Settings>("settings.toml").unwrap().pinned, "game");
task.shutdown().await;
# let _ = end.await?;
# Ok(())
# }
```

If a call panics, the task ends, `end` says so, every later call is `Stopped`, and the channels keep their last value. The panic's own
message goes to the process's panic hook and can hold what is in a file: `beals_telemetry::withhold_panic_messages` around the work
keeps it out of the logs.

## Known limits

- A file over 1 MiB isn't read, and shows as one that can't be. An edit that would make one is refused.
- A program killed between two renames of one save leaves the first files changed. The order makes that harmless for most: profiles
  before the settings that name them, and the other way round for undo.
- Undoing the step that made a file deletes the file, also if only its comments changed since. The backup has them.
- An edit counts when it is saved. One that is live before that, such as a drag, is an overlay of the app's own `Core`, which saves it
  from `Core::tick`.

MIT licensed.
