# The config store of a daemon: `beals-store`

2026-12-24. Item 20 of [candidates.md](../../candidates.md). tavo's `../tavo/crates/tavo-daemon/src/config/` and PCPanel-rs's
`../PCPanel-rs/crates/pcpanel-daemon/src/config/` are one design, copied and then changed on both sides.

## Intent

A daemon has several TOML files that people edit by hand while windows and commands change them too. The store keeps them
in memory, takes in hand edits, saves a change in all of its files or in none, and has one undo history for all of it. It
holds the user's data, so it never loses a hand edit, never leaves a half-written set behind without saying so, and never
undoes over what somebody wrote since.

## Where: a crate of its own

Not a feature of `beals-config`. That crate works on text in memory, for windows and command lines too, and its `files`
feature brings nothing but `beals-files`. The store needs `beals-files` with `watch`, `backup` and `history`, and `tokio` and
`tracing`. A feature that turns a parser into a daemon's task would make its README, tests and feature checks about two
things. The store uses only public functions of `beals-config` and `beals-files`, so nothing pulls it in there.

## The idea that makes it small: the history holds what the files hold

PCPanel-rs's steps hold the config *in use*: the files with secrets joined in, defaults for a panel whose file is missing or for
another model, and drags that aren't saved yet. So each of those needs a rule to keep it out of undo, and there are five
places that set the config in use. The shared store knows only files: a name (`settings.toml`, `profiles/main.toml`) and the
value that the file's text reads as. What the app makes of them is a function of the app's, run on each change.

## The interface

```rust,ignore
let rules = Rules {
    app: "myapp",                                   // in the names of temporary files
    folder, makes_folder: true, backups,            // paths; `false` for a config folder that the user chose
    files: vec![NamedFile::of::<SettingsFile>("settings.toml")],          // each always has a value
    folders: vec![FileFolder::of::<ProfileFile>("profiles", is_valid_id)], // one file per profile
};
let mut store = Store::open(RealFs::new("myapp").refusing_links(is_elevated), rules);
store.files().get::<SettingsFile>("settings.toml");
store.edit(&Edit::new("Renamed main"), |files| files.set("profiles/main.toml", &profile), now)?;
store.undo(now)?; store.redo(now)?; store.rescan(); store.status();
store.create("profiles/default.toml", &default_profile, now)?;  // no step
store.restore(backup_name, "Restored settings.toml", now)?;

let (view, opened) = open(rules.places(), move || Store::open(fs, rules)).await?; // the first view, for the channels
let (task, end) = opened.run(move |view| /* send its parts */);
task.call(|store| store.undo(now)).await??;
```

`Files` is the value of every file by name (typed in and out; inside, `beals_config::Value`). The store is synchronous and
generic over `Fs`. Around it, `Task<C>` owns any `C: Core` (the store itself, or an app's struct with a store in it): one
tokio task that runs calls in order on the blocking pool, follows the watcher, looks every 30 s, wakes for the app's own
deadlines, and gives a `View` to publish after each call. The app sends the parts of it to its channels.

One function changes the files in use (`Store::take_in`). It compares what the files gave before and after, puts what is no
edit (a late load, a file the program made, an undo) into the step's `before`, and makes the step from the rest.

## What each app keeps

| | tavo | PCPanel-rs |
|---|---|---|
| Its files as its `Config`, and back | `profiles` and `settings` | also `split_secrets`, `join_secrets`, kept tokens |
| Labels of its edits; the text of problems | yes | yes |
| Beside the store, in its `Core` | the mode of the last run | connected panels and their defaults, a wrong model, active profiles, the welcome dialog, drags that aren't saved |
| `state.toml` | `StateFile` | `StateFile` |

The label of a hand edit ("Edited profiles/main.toml", "Edited 3 config files") is the same in both, so the store makes it.

## How each moves

**tavo:** `core.rs`, `transaction.rs` and most of `edit.rs` and `mod.rs` go. `config/mod.rs` keeps `ConfigStore` as a thin
wrapper: `Config::from(&Files)`, `Change` run on a `Config` and written back with `set`, and three `watch` channels fed from
the view. `by` becomes `Edit::target`. The `last_mode` rule reads `FileStatus::is_loaded` of `settings.toml`.

**PCPanel-rs:** second, as it is more work. `Tracked`, scanning, `transaction.rs`, undo and the task go; `Core` stays as the
app's `impl Core` with a `Store` inside. `secrets.toml` is a `NamedFile` with `at` and `private`. The config in use is
computed in one place, `view`. A drag stays an overlay of the app's: it is live at once and saved by an `edit` with
`StepKind::Merge` that puts it on the file with `rebase`. Making a panel's file is `create`.

**Tried on copies of both** (2026-12-24, on Linux). tavo's `config_edit.rs` with its tests and `tavo_tests.rs`, unchanged but for the
import of three status types, pass on a `ConfigStore` of about 170 lines around this crate. The files it replaces have about 2,600
lines without tests. For PCPanel-rs only its files were tried: random device files, settings and secrets go through edits, undo and
redo.

## Where the two differ, and what was taken

| | Taken |
|---|---|
| A file over 1 MiB isn't read; line endings and byte order mark stay; a backup that wouldn't load isn't restored | tavo's |
| Links refused when elevated | tavo's, through `RealFs::refusing_links`. The error is that the file couldn't be saved, no longer "refused" |
| `settings.toml` and `secrets.toml` are used together: while one is broken both keep their values | PCPanel-rs's, for all `NamedFile`s |
| Two names that differ only in letter case: neither is used | PCPanel-rs's |
| A file the program made, that nobody touched, counts as missing for undo | PCPanel-rs's |
| A change without a step ends the merging of a drag | PCPanel-rs's |
| Last save and last view at shutdown; the receivers stay open after a panic | PCPanel-rs's |
| What a restore did: nothing, the text only, or a step | PCPanel-rs's |

New in both: a hand edit just before a restore is a step of its own.

Different for PCPanel-rs's users, all by "the history holds what the files hold":

- Undoing a hand edit that changed a panel's `model` works, and so does bringing back a file deleted during a mismatch. Both
  were refused, with "fix it by hand".
- A Discord login changed *by hand* in `secrets.toml` is a step. One that the app saves isn't (`StepKind::None`), and undo of
  another change leaves it alone, because only the step's own difference is merged in.
- If a file is changed by hand during a drag, the drag's save comes after the hand edit's step, so undo takes back the drag first.
- Settings and secrets are merged as two files. If somebody deleted a server by hand while a window changed only its token, the server
  stays deleted and the token is left over (`rebase_settings` brings the server back). The app can still merge its way in `edit`.
- `secrets.toml` is written once in a save and not twice (added first, removed last). Only a power cut between two renames shows the
  difference: a server without its token.

## Left out

- **Drags that go live before they are saved** (half of PCPanel-rs's `edit.rs`). tavo has none, and what is live belongs to the config
  in use, which the store doesn't know.
- **The list of files an edit may touch.** `Files::changed` tells the app, inside its change.
- Checks across files (`check_device`, a profile named in the settings that is gone): the app adds them to its status.

## What must not happen, and the test for it

Each with `TestFs` failing or changing a file at every step in turn, for an edit, an undo and a redo over three files:

- **A half-written set:** after a failed call every file has its old bytes and the store its old values, and the same call then works.
- **A lost hand edit:** a file changed by hand just before any write keeps the change, which is also its own step.
- **A failed rollback:** the error names the file that couldn't be put back; the next look takes it in as an edit.
- **An undo over a hand edit:** it is merged field by field, a file that came back by hand stays, a comment stays.
- **A vanished folder, a locked file, a half copy** (a broken or cut file, a folder that goes during the look): no deletion.
