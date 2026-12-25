//! An edit, an undo and a redo over five files, with each call to the file system failing in turn, and with a hand edit
//! just before each. In memory, as there are thousands of them.

mod common;

use std::collections::BTreeMap;
use std::io;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use beals_files::{Fs, MemoryFs, Meta, Replaced};
use beals_store::{Edit, Files, Store, StoreError};
use common::*;

/// What happens at a call. The first one is 0.
enum Plan {
    Nothing,
    /// This one fails.
    Fail(usize, fn() -> io::Error),
    /// This one and all after it fail: the disk is gone.
    Dead(usize),
    /// Just before this one, somebody edits a file.
    HandEdit(usize, Box<dyn FnOnce() + Send>),
}

/// Files in memory, which count the calls and do what a [`Plan`] says.
#[derive(Clone)]
struct CountingFs(Arc<Mutex<(usize, Plan)>>, MemoryFs);

impl CountingFs {
    fn plan(&self, plan: Plan) {
        *self.0.lock().unwrap() = (0, plan);
    }

    /// Whether the plan's call was reached. It's over then.
    fn stop(&self) -> bool {
        let (calls, plan) = std::mem::replace(&mut *self.0.lock().unwrap(), (0, Plan::Nothing));
        match plan {
            Plan::Nothing => true,
            Plan::Fail(at, _) | Plan::Dead(at) | Plan::HandEdit(at, _) => calls > at,
        }
    }

    fn call(&self) -> io::Result<()> {
        let mut state = self.0.lock().unwrap();
        let n = state.0;
        state.0 += 1;
        match &state.1 {
            Plan::Fail(at, error) if n == *at => return Err(error()),
            Plan::Dead(at) if n >= *at => return Err(io::Error::from(io::ErrorKind::Other)),
            Plan::HandEdit(at, _) if n == *at => {
                let plan = std::mem::replace(&mut state.1, Plan::Nothing);
                if let Plan::HandEdit(_, edit) = plan {
                    edit();
                }
            }
            _ => {}
        }
        Ok(())
    }
}

impl Fs for CountingFs {
    fn read(&self, path: &Path) -> io::Result<Option<Vec<u8>>> {
        self.call()?;
        self.1.read(path)
    }
    fn list(&self, dir: &Path) -> io::Result<Option<Vec<String>>> {
        self.call()?;
        self.1.list(dir)
    }
    fn metadata(&self, path: &Path) -> io::Result<Option<Meta>> {
        self.call()?;
        self.1.metadata(path)
    }
    fn create_dir(&self, dir: &Path, private: bool) -> io::Result<()> {
        self.call()?;
        self.1.create_dir(dir, private)
    }
    fn replace(
        &self,
        path: &Path,
        expected: Option<&[u8]>,
        new: Option<&[u8]>,
        private: bool,
    ) -> io::Result<Replaced> {
        self.call()?;
        self.1.replace(path, expected, new, private)
    }
    fn remove(&self, path: &Path) -> io::Result<()> {
        self.call()?;
        self.1.remove(path)
    }
    fn pause(&self, _: Duration) {}
}

const FIVE: [&str; 5] = [
    SETTINGS,
    SECRETS,
    "profiles/changed.toml",
    "profiles/deleted.toml",
    "profiles/new.toml",
];

type Texts = BTreeMap<&'static str, Option<String>>;

/// The files, without the calls counted.
struct World(MemoryFs);

impl World {
    fn write(&self, name: &str, text: &str) {
        let path = path_in(Path::new("/"), name);
        self.0.create_dir(path.parent().unwrap(), false).unwrap();
        let old = self.0.read(&path).unwrap();
        let written = (self.0).replace(&path, old.as_deref(), Some(text.as_bytes()), false);
        assert_eq!(written.unwrap(), Replaced::Done);
    }

    fn text(&self, name: &str) -> Option<String> {
        let bytes = self.0.read(&path_in(Path::new("/"), name)).unwrap()?;
        Some(String::from_utf8(bytes).unwrap())
    }

    fn texts(&self) -> Texts {
        FIVE.map(|name| (name, self.text(name))).into()
    }

    fn backups(&self) -> Vec<String> {
        let folder = Path::new("/data/backups");
        let names = self.0.list(folder).unwrap().unwrap_or_default();
        let read = |name: &String| self.0.read(&folder.join(name)).unwrap().unwrap();
        names
            .iter()
            .map(|name| String::from_utf8(read(name)).unwrap())
            .collect()
    }

    /// A plan: `from` becomes `to` in the file `name`, if it's there, just before call `n`.
    fn hand_edit(
        &self,
        n: usize,
        name: &'static str,
        from: &'static str,
        to: &'static str,
    ) -> Plan {
        let world = World(self.0.clone());
        Plan::HandEdit(
            n,
            Box::new(move || {
                if let Some(text) = world.text(name) {
                    assert!(text.contains(from), "{text}");
                    world.write(name, &text.replace(from, to));
                }
            }),
        )
    }
}

fn start() -> (World, CountingFs, Store<CountingFs>) {
    let world = World(MemoryFs::default());
    world.write(SETTINGS, "version = 1\n# mine\nauto = true\n");
    world.write(SECRETS, "password = \"old\"\nlogin = \"me\"\n");
    world.write(
        "profiles/changed.toml",
        &format!("# mine\n{}", profile_text("Old")),
    );
    world.write("profiles/deleted.toml", &profile_text("Goes"));
    let fs = CountingFs(Arc::new(Mutex::new((0, Plan::Nothing))), world.0.clone());
    let store = Store::open(fs.clone(), rules(Path::new("/")));
    (world, fs, store)
}

/// Changes all five files.
fn change_all(files: &mut Files) -> Result<(), String> {
    let mut settings: Settings = files.get(SETTINGS).unwrap();
    settings.auto = false;
    files.set(SETTINGS, &settings)?;
    let mut secrets: Secrets = files.get(SECRETS).unwrap();
    secrets.password = "new".into();
    files.set(SECRETS, &secrets)?;
    let mut profile: Profile = files.get("profiles/changed.toml").unwrap();
    profile.name = "New".into();
    files.set("profiles/changed.toml", &profile)?;
    files.remove("profiles/deleted.toml");
    files.set("profiles/new.toml", &Profile::default())
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum What {
    Edit,
    Undo,
    Redo,
}

impl What {
    const ALL: [What; 3] = [What::Edit, What::Undo, What::Redo];

    /// Does what has to come before.
    fn prepare(self, store: &mut Store<CountingFs>) {
        if self != What::Edit {
            What::Edit.run(store).unwrap();
        }
        if self == What::Redo {
            What::Undo.run(store).unwrap();
        }
    }

    /// Whether there was something to do.
    fn try_run(self, store: &mut Store<CountingFs>) -> Result<bool, StoreError> {
        Ok(match self {
            What::Edit => store.edit(&Edit::new("All"), change_all, at(5000))?,
            What::Undo => store.undo(at(6000))?.is_some(),
            What::Redo => store.redo(at(7000))?.is_some(),
        })
    }

    fn run(self, store: &mut Store<CountingFs>) -> Result<(), StoreError> {
        self.try_run(store).map(|done| assert!(done))
    }
}

/// `what`, where nothing goes wrong: the files after it.
fn after(what: What) -> Texts {
    let (world, _, mut store) = start();
    what.prepare(&mut store);
    what.run(&mut store).unwrap();
    world.texts()
}

#[test]
fn a_call_that_fails_leaves_all_files_or_none_changed() {
    let errors: [fn() -> io::Error; 2] = [
        || io::ErrorKind::PermissionDenied.into(),
        // Windows' sharing violation, which goes away.
        || io::Error::from_raw_os_error(32),
    ];
    for what in What::ALL {
        let expected = after(what);
        for error in errors {
            let mut failures = 0;
            for n in 0.. {
                let (world, fs, mut store) = start();
                what.prepare(&mut store);
                let (old, files, history) = (world.texts(), store.files(), steps(&store));
                let status = store.history().status();
                fs.plan(Plan::Fail(n, error));
                let result = what.run(&mut store);
                if !fs.stop() {
                    assert!(n > 15, "only {n} calls");
                    break;
                }
                if let Err(e) = result {
                    failures += 1;
                    let now = world.texts();
                    assert_eq!(now, old, "{what:?}, call {n}: {e}");
                    assert_eq!(store.files(), files, "{what:?}, call {n}");
                    assert_eq!(steps(&store), history);
                    assert_eq!(store.history().status(), status);
                    // What it knows is still right: the same works now, with nothing taken for a hand edit.
                    what.run(&mut store).unwrap();
                    let more = usize::from(what == What::Edit);
                    assert_eq!(steps(&store), history + more, "{what:?}, call {n}");
                }
                assert_eq!(world.texts(), expected, "{what:?}, call {n}");
                let view = store.files();
                store.rescan();
                assert!(Arc::ptr_eq(&view, &store.files()));
            }
            // A backup, a folder or a write that can't be made is an error. A read that fails once isn't.
            let is_locked = error().raw_os_error().is_some();
            assert!(is_locked || failures > 4, "{what:?}: {failures}");
        }
    }
}

#[test]
fn a_disk_that_goes_away_says_which_files_are_not_as_they_were() {
    for what in What::ALL {
        let mut partial = 0;
        for n in 0.. {
            let (world, fs, mut store) = start();
            what.prepare(&mut store);
            let (old, files) = (world.texts(), store.files());
            fs.plan(Plan::Dead(n));
            let result = what.run(&mut store);
            if !fs.stop() {
                break;
            }
            let now = world.texts();
            let Err(error) = result else {
                // Only what comes after the last write failed.
                assert_eq!(now, after(what));
                continue;
            };
            assert_eq!(store.files(), files);
            let error = error.to_string();
            for name in FIVE {
                let is_named = error.contains(&format!("{name} couldn't be put back"));
                assert_eq!(
                    now[name] != old[name],
                    is_named,
                    "{what:?}, call {n}: {error}"
                );
            }
            if now != old {
                partial += 1;
                // The next look takes in what's there, as an edit that can be undone.
                store.rescan();
                assert_ne!(store.files(), files);
                store.undo(at(9000)).unwrap();
                assert_eq!(store.files(), files, "{what:?}, call {n}");
            }
        }
        assert!(partial > 2, "{what:?}: {partial}");
    }
}

#[test]
fn a_hand_edit_at_any_moment_stays_and_so_does_the_change() {
    // A file that all three change, and what is edited in it by hand.
    let edits = [
        (
            "profiles/changed.toml",
            "version = 1",
            "version = 1\nspeed = 7 # hand",
        ),
        (SETTINGS, "# mine", "keep = 7 # hand"),
        (SECRETS, "login = \"me\"", "login = \"you\" # hand"),
    ];
    for what in What::ALL {
        let expected = after(what);
        for (name, from, to) in edits {
            for n in 0.. {
                let (world, fs, mut store) = start();
                what.prepare(&mut store);
                fs.plan(world.hand_edit(n, name, from, to));
                let result = what.try_run(&mut store);
                if !matches!(fs.0.lock().unwrap().1, Plan::Nothing) {
                    assert!(n > 15, "only {n} calls");
                    break;
                }
                let context = format!("{what:?} of {name}, call {n}");
                let done = result.unwrap_or_else(|e| panic!("{context}: {e}"));
                store.rescan();
                let now = world.texts();
                if what == What::Edit {
                    let mut wanted = expected.clone();
                    let edited = wanted[name].as_ref().unwrap().replace(from, to);
                    wanted.insert(name, Some(edited));
                    assert_eq!(now, wanted, "{context}");
                    // Taking back the change keeps the hand edit too, whichever step is the newest.
                    let mut labels = Vec::new();
                    while let Some(step) = store.undo(at(9000)).unwrap() {
                        labels.push(step.label);
                    }
                    labels.sort();
                    assert_eq!(
                        labels,
                        ["All".to_owned(), format!("Edited {name}")],
                        "{context}"
                    );
                } else {
                    let label = format!("Edited {name}");
                    let newest = |step: Option<&beals_files::Step<Files>>| {
                        step.is_some_and(|step| step.label == label)
                    };
                    if newest(store.history().next_redo()) {
                        // It came before the look, so it was the newest step, and undo took it back.
                        assert_eq!(what, What::Undo, "{context}");
                        store.redo(at(9000)).unwrap();
                    } else {
                        assert!(newest(store.history().next_undo()), "{context}");
                        // Before the look, it cleared redo.
                        assert!(done || what == What::Redo, "{context}");
                    }
                    let now = world.texts();
                    let text = now[name].as_ref().unwrap();
                    assert!(text.contains(to), "{context}: {text}");
                }
            }
        }
    }
}

#[test]
fn a_file_that_is_deleted_while_somebody_edits_it_is_in_the_backups() {
    let mut edited = 0;
    for n in 0.. {
        let (world, fs, mut store) = start();
        let name = "profiles/deleted.toml";
        fs.plan(world.hand_edit(n, name, "Goes", "By hand"));
        // Whether the edit came before the file was gone: it's the only one that writes the file again.
        let seen = Arc::new(Mutex::new(false));
        if let Plan::HandEdit(_, edit) = &mut fs.0.lock().unwrap().1 {
            let (world, seen) = (World(world.0.clone()), Arc::clone(&seen));
            let make = std::mem::replace(edit, Box::new(|| {}));
            *edit = Box::new(move || {
                *seen.lock().unwrap() = world.text(name).is_some();
                make();
            });
        }
        What::Edit.run(&mut store).unwrap();
        if matches!(fs.0.lock().unwrap().1, Plan::HandEdit(..)) {
            break;
        }
        assert_eq!(world.text(name), None);
        if *seen.lock().unwrap() {
            edited += 1;
            let backups = world.backups();
            assert!(
                backups.iter().any(|text| text.contains("By hand")),
                "call {n}: {backups:?}"
            );
        }
    }
    assert!(edited > 15, "{edited}");
}
