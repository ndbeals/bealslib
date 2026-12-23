//! Focus and window lists on a real compositor. They open, focus and close windows, so they only run in
//! the containers of `mise run test-wayland`, which set `BEALS_WAYLAND_TESTS` to the compositor's name and
//! start a new headless one for each test.
#![cfg(all(
    target_os = "linux",
    feature = "focus",
    feature = "icons",
    feature = "session"
))]

use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::{Receiver, channel};
use std::thread;
use std::time::{Duration, Instant};

use beals_platform::{
    FocusFilter, Focused, Window, WindowEvent, WindowId, app_icon, app_windows, backends, exe_icon,
    focused, idle_time, watch_attention, watch_focus, watch_windows,
};
use wayland_client::globals::{GlobalListContents, registry_queue_init};
use wayland_client::protocol::wl_registry::{self, WlRegistry};
use wayland_client::{Connection, Dispatch, QueueHandle, delegate_noop};
use wayland_protocols_plasma::fake_input::client::org_kde_kwin_fake_input::OrgKdeKwinFakeInput as FakeInput;
use wayland_protocols_wlr::virtual_pointer::v1::client::zwlr_virtual_pointer_manager_v1::ZwlrVirtualPointerManagerV1 as Pointers;
use wayland_protocols_wlr::virtual_pointer::v1::client::zwlr_virtual_pointer_v1::ZwlrVirtualPointerV1 as Pointer;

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

/// Runs KWin's `change` of the window `w` with this app id.
fn kwin_window(name: &str, change: &str) {
    let find = format!("workspace.windowList().find(w => w.resourceClass == '{name}')");
    compositor("nop", &format!("const w = {find}; {change};"));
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

/// A program that acts as a mouse.
struct Mouse;

impl Dispatch<WlRegistry, GlobalListContents> for Mouse {
    fn event(
        _: &mut Self,
        _: &WlRegistry,
        _: wl_registry::Event,
        _: &GlobalListContents,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

delegate_noop!(Mouse: ignore FakeInput);
delegate_noop!(Mouse: Pointers);
delegate_noop!(Mouse: Pointer);

fn move_the_mouse() {
    let connection = Connection::connect_to_env().unwrap();
    let (globals, mut queue) = registry_queue_init(&connection).unwrap();
    if on_kwin() {
        let mouse: FakeInput = globals.bind(&queue.handle(), 1..=1, ()).unwrap();
        mouse.authenticate("tests".into(), "to move the mouse".into());
        mouse.pointer_motion(5.0, 5.0);
    } else {
        let mice: Pointers = globals.bind(&queue.handle(), 1..=1, ()).unwrap();
        let mouse = mice.create_virtual_pointer(None, &queue.handle(), ());
        mouse.motion(0, 5.0, 5.0);
        mouse.frame();
    }
    queue.roundtrip(&mut Mouse).unwrap();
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
    // KWin tells the order a moment after the focus.
    let in_order = |wanted: [WindowId; 3]| {
        wait_for("the order", || {
            let windows = app_windows().unwrap();
            windows.iter().map(|w| w.id).eq(wanted).then_some(windows)
        })
    };
    in_order([c, b, a]);
    focus("a");
    let windows = in_order([a, c, b]);
    assert_eq!(focused().unwrap().unwrap().window, Some(a));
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

/// The terminal of these tests is installed like any app.
#[test]
#[ignore = "live: needs a compositor's container"]
fn live_an_installed_app_has_an_icon() {
    if !in_the_container() {
        return;
    }
    for icon in [app_icon("foot", 48), exe_icon("/usr/bin/foot".as_ref(), 48)] {
        let icon = icon.unwrap().expect("no icon");
        assert_eq!((icon.width, icon.height), (48, 48));
        assert!(icon.bgra.as_chunks::<4>().0.iter().any(|p| p[3] == 255));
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

#[test]
#[ignore = "live: needs a compositor's container"]
fn live_the_idle_time_counts_from_the_last_input() {
    if !in_the_container() {
        return;
    }
    let started = Instant::now();
    assert_eq!(idle_time().unwrap(), Duration::ZERO);
    thread::sleep(Duration::from_millis(1500));
    let idle = idle_time().unwrap();
    // KWin's timers may be 5% early.
    let (least, early) = (Duration::from_millis(1300), Duration::from_millis(100));
    assert!(
        idle >= least && idle <= started.elapsed() + early,
        "{idle:?}"
    );
    let moved = Instant::now();
    move_the_mouse();
    wait_for("the input to count", || {
        (idle_time().unwrap() == Duration::ZERO).then_some(())
    });
    thread::sleep(Duration::from_millis(1500));
    let idle = idle_time().unwrap();
    assert!(idle >= least && idle <= moved.elapsed() + early, "{idle:?}");
}

#[test]
#[ignore = "live: needs a compositor's container"]
fn live_kde_tells_which_windows_are_on_the_current_desktop() {
    if !in_the_container() {
        return;
    }
    let is_here = |id| {
        let windows = app_windows().unwrap();
        let window = windows.iter().find(|w| w.id == id).unwrap();
        window.on_current_desktop
    };
    let (_a, a) = open("a");
    if !on_kwin() {
        return assert_eq!(is_here(a), None);
    }
    assert_eq!(is_here(a), Some(true));
    let (send, events) = channel();
    let _watch = watch_windows(move |event| {
        let _ = send.send(event);
    })
    .unwrap();
    for (n, here) in [(2, false), (1, true)] {
        workspace(n);
        until(&events, &WindowEvent::Appeared(a));
        wait_for("the desktop", || (is_here(a) == Some(here)).then_some(()));
    }
    // One on all desktops is on the second too. The other window tells when the switch is done.
    let (_b, b) = open("b");
    kwin_window("a", "w.onAllDesktops = true");
    workspace(2);
    wait_for("the switch", || (is_here(b) == Some(false)).then_some(()));
    assert_eq!(is_here(a), Some(true));
}

#[test]
#[ignore = "live: needs a compositor's container"]
fn live_kde_tells_which_apps_want_attention() {
    if !in_the_container() {
        return;
    }
    let (_a, _) = open("a");
    let (_b, _) = open("b");
    let (send, apps) = channel();
    let watch = watch_attention(move |app| {
        let _ = send.send(app.id);
    });
    if !on_kwin() {
        return assert!(watch.is_err());
    }
    let watch = watch.unwrap();
    assert_eq!(watch.backend(), "plasma-window-management");
    kwin_window("a", "w.demandsAttention = true");
    assert_eq!(apps.recv_timeout(SOON), Ok(Some("a".into())));
    // The end of it isn't told, and the next time is.
    kwin_window("a", "w.demandsAttention = false");
    assert!(apps.recv_timeout(Duration::from_millis(300)).is_err());
    kwin_window("a", "w.demandsAttention = true");
    assert_eq!(apps.recv_timeout(SOON), Ok(Some("a".into())));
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
