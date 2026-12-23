//! Focus and window lists on a real compositor. They open, focus and close windows, so they only run in
//! the containers of `mise run test-wayland`, which set `BEALS_WAYLAND_TESTS` to the compositor's name and
//! start a new headless one for each test.
#![cfg(all(target_os = "linux", feature = "focus"))]

use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::{Receiver, channel};
use std::thread;
use std::time::{Duration, Instant};

use beals_platform::{
    FocusFilter, Focused, Window, WindowEvent, WindowId, app_windows, backends, focused,
    watch_focus, watch_windows,
};

const SOON: Duration = Duration::from_secs(5);

/// Not for the user's own desktop: these tests take focus.
fn in_the_container() -> bool {
    std::env::var_os("BEALS_WAYLAND_TESTS").is_some()
}

fn on_kwin() -> bool {
    std::env::var("BEALS_WAYLAND_TESTS").unwrap() == "kwin"
}

fn run(program: &str, args: &[&str]) {
    let done = Command::new(program).args(args).output().unwrap();
    assert!(done.status.success(), "{program} {args:?}: {done:?}");
}

/// Has the compositor do something: a sway command, or a KWin script.
fn compositor(sway: &str, kwin: &str) {
    if !on_kwin() {
        return run("swaymsg", &[sway]);
    }
    static SCRIPTS: AtomicU32 = AtomicU32::new(0);
    let n = SCRIPTS.fetch_add(1, Ordering::Relaxed);
    let script = format!("{}/{n}.js", std::env::var("XDG_RUNTIME_DIR").unwrap());
    std::fs::write(&script, kwin).unwrap();
    let call = |method: &str, args: &[&str]| {
        let method = format!("org.kde.kwin.Scripting.{method}");
        let to = [
            "--session",
            "--print-reply",
            "--dest=org.kde.KWin",
            "/Scripting",
            &method,
        ];
        run("dbus-send", &[&to[..], args].concat());
    };
    call("loadScript", &[&format!("string:{script}")]);
    call("start", &[]);
}

fn focus(name: &str) {
    compositor(
        &format!("[app_id={name}] focus"),
        &format!(
            "workspace.activeWindow = workspace.windowList().find(w => w.resourceClass == '{name}');"
        ),
    );
}

fn close(name: &str) {
    compositor(
        &format!("[app_id={name}] kill"),
        &format!("workspace.windowList().find(w => w.resourceClass == '{name}').closeWindow();"),
    );
}

fn workspace(n: u8) {
    compositor(
        &format!("workspace {n}"),
        &format!(
            "if (workspace.desktops.length < 2) workspace.createDesktop(1, 'second');
            workspace.currentDesktop = workspace.desktops[{n} - 1];"
        ),
    );
}

/// A terminal window, closed on drop.
struct Term(Child);

impl Drop for Term {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn wait_for<T>(what: &str, mut check: impl FnMut() -> Option<T>) -> T {
    let start = Instant::now();
    loop {
        if let Some(found) = check() {
            return found;
        }
        assert!(start.elapsed() < SOON, "waited too long for {what}");
        thread::sleep(Duration::from_millis(10));
    }
}

/// Opens a window that runs `script` and waits until it is in front.
fn open_running(name: &str, script: &str) -> (Term, WindowId) {
    let term = Command::new("foot")
        .args([&format!("--app-id={name}"), &format!("--title={name}")])
        .args(["sh", "-c", script])
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let term = Term(term);
    let id = wait_for(name, || {
        let front = focused().unwrap()?;
        (front.app?.id.as_deref() == Some(name)).then_some(front.window?)
    });
    (term, id)
}

fn open(name: &str) -> (Term, WindowId) {
    open_running(name, "sleep 100")
}

fn names(windows: &[Window]) -> Vec<&str> {
    windows.iter().map(|w| w.title.as_str()).collect()
}

/// Reads events until `wanted` comes.
fn until<T: PartialEq + std::fmt::Debug>(events: &Receiver<T>, wanted: &T) {
    let mut seen = vec![];
    while seen.last() != Some(wanted) {
        match events.recv_timeout(SOON) {
            Ok(event) => seen.push(event),
            Err(_) => panic!("no {wanted:?} after {seen:?}"),
        }
    }
}

#[test]
#[ignore = "live: needs a compositor's container"]
fn live_the_window_focused_last_is_listed_first() {
    if !in_the_container() {
        return;
    }
    assert_eq!(app_windows().unwrap(), []);
    assert_eq!(focused().unwrap(), None);
    let (term_a, a) = open("a");
    let (_b, b) = open("b");
    let (_c, c) = open("c");
    assert_eq!(names(&app_windows().unwrap()), ["c", "b", "a"]);
    focus("a");
    wait_for("a in front", || {
        (focused().unwrap()?.window == Some(a)).then_some(())
    });
    let windows = app_windows().unwrap();
    assert_eq!(windows.iter().map(|w| w.id).collect::<Vec<_>>(), [a, c, b]);
    assert_eq!(windows[0].title, "a");
    let app = &windows[0].app;
    assert_eq!(app.id.as_deref(), Some("a"));
    let backend = backends().windows.unwrap().unwrap();
    if on_kwin() {
        assert_eq!(backend, "plasma-window-management");
        assert_eq!(app.pid, Some(term_a.0.id()));
        assert_eq!(app.exe.as_deref(), Some("/usr/bin/foot".as_ref()));
        assert_eq!(app.name, "foot");
    } else {
        assert_eq!(backend, "wlr-foreign-toplevel");
        assert_eq!(
            (app.pid, app.exe.as_deref(), app.name.as_str()),
            (None, None, "a")
        );
    }
}

#[test]
#[ignore = "live: needs a compositor's container"]
fn live_both_watches_use_the_ids_of_the_list() {
    if !in_the_container() {
        return;
    }
    let (_a, a) = open("a");
    let (_b, b) = open("b");
    let (send, focuses) = channel();
    let _focus = watch_focus(FocusFilter::All, move |f: Option<Focused>| {
        let _ = send.send(f.and_then(|f| f.window));
    })
    .unwrap();
    let (send, events) = channel();
    let _windows = watch_windows(move |event| {
        let _ = send.send(event);
    })
    .unwrap();
    focus("a");
    until(&focuses, &Some(a));
    until(&events, &WindowEvent::Focused(a));
    close("b");
    until(&events, &WindowEvent::Gone(b));
    assert_eq!(names(&app_windows().unwrap()), ["a"]);
}

#[test]
#[ignore = "live: needs a compositor's container"]
fn live_a_new_title_is_an_event() {
    if !in_the_container() {
        return;
    }
    let (send, events) = channel();
    let _windows = watch_windows(move |event| {
        let _ = send.send(event);
    })
    .unwrap();
    let (_a, a) = open_running("a", r"sleep 1; printf '\033]2;new\007'; sleep 100");
    until(&events, &WindowEvent::Appeared(a));
    wait_for("the new title", || {
        (app_windows().unwrap()[0].title == "new").then_some(())
    });
    until(&events, &WindowEvent::TitleChanged(a));
}

#[test]
#[ignore = "live: needs a compositor's container"]
fn live_an_empty_workspace_is_no_window_only_for_the_filter_all() {
    if !in_the_container() {
        return;
    }
    let (_a, a) = open("a");
    let watch = |filter| {
        let (send, seen) = channel();
        let watch = watch_focus(filter, move |f| {
            let _ = send.send(f.and_then(|f| f.window));
        });
        (watch.unwrap(), seen)
    };
    let (_all, all) = watch(FocusFilter::All);
    let (_apps, apps) = watch(FocusFilter::AppWindows);
    workspace(2);
    until(&all, &None);
    workspace(1);
    until(&all, &Some(a));
    assert_eq!(apps.recv_timeout(SOON), Ok(Some(a)));
}

#[test]
#[ignore = "live: needs a compositor's container"]
fn live_a_dropped_watch_is_quiet_and_the_others_go_on() {
    if !in_the_container() {
        return;
    }
    let (_a, a) = open("a");
    let (_b, _) = open("b");
    let start = || {
        let (send, seen) = channel();
        let watch = watch_windows(move |event| {
            let _ = send.send(event);
        });
        (watch.unwrap(), seen)
    };
    let (dropped, quiet) = start();
    let (_kept, seen) = start();
    let started = Instant::now();
    drop(dropped);
    assert!(started.elapsed() < Duration::from_secs(1));
    focus("a");
    until(&seen, &WindowEvent::Focused(a));
    assert!(quiet.try_iter().next().is_none());
}

/// The compositor's end ends the watches, and the calls say so instead of giving old windows.
#[test]
#[ignore = "live: needs a compositor's container"]
fn live_the_end_of_the_compositor_ends_the_watches() {
    if !in_the_container() {
        return;
    }
    let (_a, _) = open("a");
    let watch = watch_windows(|_| {}).unwrap();
    assert!(watch.is_running());
    run("sh", &["-c", "kill $COMPOSITOR_PID"]);
    wait_for("the watch's end", || (!watch.is_running()).then_some(()));
    assert!(app_windows().is_err());
    assert!(focused().is_err());
}
