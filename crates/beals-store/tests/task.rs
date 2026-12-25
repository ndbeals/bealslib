//! The task around a store, with the real watcher.

mod common;

use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

use beals_files::TestFs;
use beals_store::{Core, Edit, End, Files, Stopped, Store, Task, View, open};
use common::*;
use tokio::sync::watch;
use tokio::task::JoinHandle;

const LIMIT: Duration = Duration::from_secs(10);
/// Time for the look about 300 ms after the start, and for the watches it sets up. A hand edit after this can only be
/// found by the watcher: the regular look is 30 s away.
const WATCHES_READY: Duration = Duration::from_secs(1);

type TestStore = Store<TestFs>;

async fn start(env: &Env) -> (Task<TestStore>, watch::Receiver<View>, JoinHandle<End>) {
    let (fs, rules) = (env.fs.clone(), env.rules());
    let opened = open(rules.places(), move || Store::open(fs, rules)).await;
    let (view, opened) = opened.unwrap();
    let (out, views) = watch::channel(view);
    let (task, end) = opened.run(move |view| {
        out.send_if_modified(|current| {
            let is_new = *current != view;
            *current = view;
            is_new
        });
    });
    (task, views, end)
}

async fn view_where(views: &mut watch::Receiver<View>, ok: impl FnMut(&View) -> bool) {
    let found = tokio::time::timeout(LIMIT, views.wait_for(ok)).await;
    found.expect("the view didn't change in time").unwrap();
}

fn name_in(view: &View) -> Option<String> {
    let profile: Profile = view.files.get("profiles/main.toml")?;
    Some(profile.name)
}

#[tokio::test]
async fn hand_edits_are_found_and_the_stores_own_saves_are_none() {
    let env = Env::new();
    let (task, mut views, end) = start(&env).await;
    tokio::time::sleep(WATCHES_READY).await;
    // In a folder that wasn't there.
    env.write(&env.profile("main"), &profile_text("Hand"));
    view_where(&mut views, |view| name_in(view).as_deref() == Some("Hand")).await;

    let renamed = task.call(|store| rename(store, "main", "Edited", at(1)));
    assert!(renamed.await.unwrap().unwrap());
    task.published().await;
    assert_eq!(name_in(&views.borrow()).as_deref(), Some("Edited"));
    // The echo of both has time to arrive.
    tokio::time::sleep(Duration::from_millis(1200)).await;
    assert_eq!(task.call(|store| steps(store)).await, Ok(2));
    assert!(views.borrow().can_undo && !views.borrow().can_redo);

    task.shutdown().await;
    assert_eq!(end.await.unwrap(), End::Asked);
    assert_eq!(task.call(|store| steps(store)).await, Err(Stopped));
    task.shutdown().await;
}

#[tokio::test]
async fn a_call_that_panics_ends_the_task_and_keeps_the_last_view() {
    let env = Env::new();
    let (task, mut views, end) = start(&env).await;
    let panicked = task.call(|_| -> () { panic!("a test panic") }).await;
    assert_eq!(panicked, Err(Stopped));
    assert_eq!(
        tokio::time::timeout(LIMIT, end).await.unwrap().unwrap(),
        End::Panicked
    );
    assert_eq!(task.call(|_| ()).await, Err(Stopped));
    task.published().await;
    // Still open while there's a task to call.
    let quiet = tokio::time::timeout(Duration::from_millis(50), async {
        views.borrow_and_update();
        views.changed().await
    });
    assert!(quiet.await.is_err());
    drop(task);
    let closed = async { while views.changed().await.is_ok() {} };
    tokio::time::timeout(LIMIT, closed).await.unwrap();
}

#[tokio::test]
async fn one_that_cant_open_is_an_error_and_a_stopped_task_answers() {
    let env = Env::new();
    let failed = open(env.rules().places(), || -> TestStore {
        panic!("a test panic")
    });
    assert!(failed.await.is_err());
    let task = Task::<TestStore>::stopped();
    assert_eq!(task.call(|_| ()).await, Err(Stopped));
    assert_eq!(task.send(|_| ()), Err(Stopped));
    task.shutdown().await;
}

/// An app's core: a name that is typed goes live at once, and is saved a moment later.
struct Typing {
    store: TestStore,
    typed: Option<(String, Instant)>,
    ticks: Arc<AtomicU32>,
}

impl Typing {
    fn save(&mut self) {
        if let Some((name, _)) = self.typed.take() {
            let profile = Profile {
                name,
                ..Profile::default()
            };
            let set = move |files: &mut Files| files.set("profiles/main.toml", &profile);
            self.store.edit(&Edit::new("Typed"), set, at(1)).unwrap();
        }
    }
}

impl Core for Typing {
    /// The live name.
    type View = Option<String>;

    fn rescan(&mut self) {
        self.store.rescan();
    }

    fn view(&self) -> Option<String> {
        let typed = self.typed.as_ref().map(|(name, _)| name.clone());
        typed.or_else(|| {
            Some(
                self.store
                    .files()
                    .get::<Profile>("profiles/main.toml")?
                    .name,
            )
        })
    }

    fn due(&self) -> Option<Instant> {
        self.typed.as_ref().map(|(_, due)| *due)
    }

    fn tick(&mut self) {
        self.ticks.fetch_add(1, Ordering::Relaxed);
        if self.due().is_some_and(|due| due <= Instant::now()) {
            self.save();
        }
    }

    fn shutdown(&mut self) {
        self.save();
    }
}

#[tokio::test]
async fn an_apps_own_core_is_woken_when_it_says_and_saves_at_the_end() {
    let env = Env::new();
    let (fs, rules) = (env.fs.clone(), env.rules());
    let ticks = Arc::new(AtomicU32::new(0));
    let counted = Arc::clone(&ticks);
    let opened = open(rules.places(), move || Typing {
        store: Store::open(fs, rules),
        typed: None,
        ticks: counted,
    });
    let (view, opened) = opened.await.unwrap();
    assert_eq!(view, None);
    let (out, mut views) = watch::channel(view);
    let (task, end) = opened.run(move |view| {
        out.send_replace(view);
    });
    let type_name = |name: &'static str, wait: Duration| {
        move |core: &mut Typing| core.typed = Some((name.to_owned(), Instant::now() + wait))
    };
    task.send(type_name("Live", Duration::from_millis(200)))
        .unwrap();
    let live = tokio::time::timeout(
        LIMIT,
        views.wait_for(|view| view.as_deref() == Some("Live")),
    );
    live.await.unwrap().unwrap();
    assert!(!env.profile("main").exists());
    let started = Instant::now();
    while !env.profile("main").exists() {
        assert!(started.elapsed() < LIMIT);
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    // It wasn't spinning until then.
    assert!(ticks.load(Ordering::Relaxed) < 20);

    task.send(type_name("Last", Duration::from_secs(3600)))
        .unwrap();
    task.shutdown().await;
    assert_eq!(end.await.unwrap(), End::Asked);
    assert!(env.read(&env.profile("main")).contains("Last"));
    assert_eq!(views.borrow().as_deref(), Some("Last"));
}
