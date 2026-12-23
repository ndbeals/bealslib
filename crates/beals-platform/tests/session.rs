//! Session events from logind, which python-dbusmock plays on a bus of its own. They only run in the
//! container of `mise run test-wayland`, which sets `BEALS_LOGIND_TESTS` and starts a new bus for each test.
#![cfg(all(target_os = "linux", feature = "session"))]

use std::process::Command;
use std::sync::mpsc::{Receiver, channel};
use std::thread;
use std::time::{Duration, Instant};

use beals_platform::{EventKind, SLEEP_HOLD_LIMIT, SessionEvent, Watch, backends, watch_session};

const SOON: Duration = Duration::from_secs(5);
/// How long nothing must happen.
const STILL: Duration = Duration::from_millis(300);
const LOGIND: &str = "/org/freedesktop/login1";
const SESSION: &str = "/org/freedesktop/login1/session/auto";

/// Not for the user's own logind.
fn in_the_container() -> bool {
    std::env::var_os("BEALS_LOGIND_TESTS").is_some()
}

/// Calls the mock, and returns its answer as text.
fn call(object: &str, method: &str, args: &[&str]) -> String {
    let done = Command::new("gdbus")
        .args(["call", "--system", "--dest=org.freedesktop.login1"])
        .args(["--object-path", object, "--method", method])
        .args(args)
        .output()
        .unwrap();
    assert!(done.status.success(), "{method} {args:?}: {done:?}");
    String::from_utf8(done.stdout).unwrap()
}

/// Gives this process a session, which logind finds by the name "auto".
fn add_session() {
    let args = ["auto", "seat0", "1000", "tester", "true"];
    call(LOGIND, "org.freedesktop.DBus.Mock.AddSession", &args);
}

fn set_locked(locked: bool) {
    let method = "org.freedesktop.login1.Session.SetLockedHint";
    call(SESSION, method, &[&locked.to_string()]);
}

/// Sends `PrepareForSleep` or `PrepareForShutdown`, which the mock never does by itself.
fn prepare(signal: &str, begins: bool) {
    let args = [
        "org.freedesktop.login1.Manager",
        signal,
        "b",
        &format!("[<{begins}>]"),
    ];
    call(LOGIND, "org.freedesktop.DBus.Mock.EmitSignal", &args);
}

/// What delays logind now: "sleep", "shutdown", both or nothing.
fn locks() -> Vec<&'static str> {
    let held = call(LOGIND, "org.freedesktop.login1.Manager.ListInhibitors", &[]);
    assert_eq!(held.matches("'delay'").count(), held.matches("('").count());
    let mut kinds = vec!["shutdown", "sleep"];
    kinds.retain(|kind| held.contains(&format!("('{kind}'")));
    kinds
}

fn wait_for(what: &str, mut check: impl FnMut() -> bool) {
    let start = Instant::now();
    while !check() {
        assert!(start.elapsed() < SOON, "waited too long for {what}");
        thread::sleep(Duration::from_millis(10));
    }
}

fn start() -> (Watch, Receiver<SessionEvent>) {
    let (send, events) = channel();
    let watch = watch_session(move |event| {
        let _ = send.send(event);
    });
    let watch = watch.unwrap();
    // It doesn't wait for them.
    wait_for("the delay locks", || locks() == ["shutdown", "sleep"]);
    (watch, events)
}

/// The next event as text, which has no use for the hold and drops it.
fn next(events: &Receiver<SessionEvent>) -> String {
    let event = events.recv_timeout(SOON).expect("no event");
    let text = format!("{event:?}");
    text.split_once("(Hold")
        .map_or(text.clone(), |(name, _)| name.into())
}

#[test]
#[ignore = "live: needs the logind container"]
fn live_only_a_change_of_the_lock_is_an_event() {
    if !in_the_container() {
        return;
    }
    add_session();
    let (watch, events) = start();
    assert_eq!(watch.backend(), "logind");
    assert_eq!(watch.missing(), [EventKind::Display]);
    assert_eq!(backends().session, Some(Ok("logind")));
    // A request to lock, which nothing may have followed.
    call(SESSION, "org.freedesktop.login1.Session.Lock", &[]);
    assert!(events.recv_timeout(STILL).is_err());
    set_locked(true);
    assert_eq!(next(&events), "Locked(true)");
    set_locked(false);
    assert_eq!(next(&events), "Locked(false)");
}

#[test]
#[ignore = "live: needs the logind container"]
fn live_sleep_waits_for_the_hold() {
    if !in_the_container() {
        return;
    }
    add_session();
    let (_watch, events) = start();
    assert_eq!(locks(), ["shutdown", "sleep"]);
    prepare("PrepareForSleep", true);
    let Ok(SessionEvent::Sleeping(hold)) = events.recv_timeout(SOON) else {
        panic!("not told of the sleep");
    };
    assert_eq!(locks(), ["shutdown", "sleep"]);
    drop(hold);
    wait_for("the sleep to go on", || locks() == ["shutdown"]);
    set_locked(true);
    assert_eq!(next(&events), "Locked(true)");
    prepare("PrepareForSleep", false);
    assert_eq!(next(&events), "Woke");
    assert_eq!(next(&events), "Locked(true)");
    wait_for("the lock for the next sleep", || {
        locks() == ["shutdown", "sleep"]
    });
}

/// The first delay lock can make logind start polkit, which takes seconds on a slow PC.
#[test]
#[ignore = "live: needs the logind container"]
fn live_a_slow_delay_lock_does_not_fail_the_start() {
    if !in_the_container() {
        return;
    }
    add_session();
    let slow = "import os, time; time.sleep(4); ret = dbus.types.UnixFd(os.open('/dev/null', 0))";
    let args = [
        "org.freedesktop.login1.Manager",
        "Inhibit",
        "ssss",
        "h",
        slow,
    ];
    call(LOGIND, "org.freedesktop.DBus.Mock.AddMethod", &args);
    let (send, events) = channel();
    let watch = watch_session(move |event| {
        let _ = send.send(event);
    })
    .unwrap();
    assert_eq!(watch.missing(), [EventKind::Display]);
    set_locked(true);
    assert_eq!(next(&events), "Locked(true)");
}

#[test]
#[ignore = "live: needs the logind container"]
fn live_a_kept_hold_ends_at_its_limit() {
    if !in_the_container() {
        return;
    }
    let (_watch, events) = start();
    let started = Instant::now();
    prepare("PrepareForSleep", true);
    let _kept = events.recv_timeout(SOON).unwrap();
    wait_for("the limit", || locks() == ["shutdown"]);
    let took = started.elapsed();
    assert!(
        took >= SLEEP_HOLD_LIMIT && took < SLEEP_HOLD_LIMIT * 2,
        "{took:?}"
    );
}

#[test]
#[ignore = "live: needs the logind container"]
fn live_a_shutdown_waits_for_the_hold_and_can_be_cancelled() {
    if !in_the_container() {
        return;
    }
    let (_watch, events) = start();
    for _ in 0..2 {
        prepare("PrepareForShutdown", true);
        let Ok(SessionEvent::Ending(hold)) = events.recv_timeout(SOON) else {
            panic!("not told of the shutdown");
        };
        assert_eq!(locks(), ["shutdown", "sleep"]);
        drop(hold);
        wait_for("the shutdown to go on", || locks() == ["sleep"]);
        prepare("PrepareForShutdown", false);
        wait_for("the next lock", || locks() == ["shutdown", "sleep"]);
    }
    assert!(events.try_recv().is_err());
}

/// A service of the system, say.
#[test]
#[ignore = "live: needs the logind container"]
fn live_without_a_session_only_the_lock_is_missing() {
    if !in_the_container() {
        return;
    }
    let (watch, events) = start();
    assert_eq!(watch.missing(), [EventKind::Display, EventKind::Lock]);
    prepare("PrepareForSleep", true);
    assert_eq!(next(&events), "Sleeping");
    prepare("PrepareForSleep", false);
    assert_eq!(next(&events), "Woke");
    assert!(events.recv_timeout(STILL).is_err());
}

#[test]
#[ignore = "live: needs the logind container"]
fn live_a_slow_callback_holds_up_only_its_own_watch() {
    if !in_the_container() {
        return;
    }
    add_session();
    let (release, blocked) = channel::<()>();
    let (called, is_called) = channel();
    let _slow = watch_session(move |_| {
        let _ = called.send(());
        let _ = blocked.recv();
    })
    .unwrap();
    let (_watch, events) = start();
    for locked in [true, false] {
        set_locked(locked);
        assert_eq!(next(&events), format!("Locked({locked})"));
        if locked {
            is_called.recv_timeout(SOON).unwrap();
        }
    }
    drop(release);
}

#[test]
#[ignore = "live: needs the logind container"]
fn live_a_dropped_watch_is_quiet_and_holds_nothing() {
    if !in_the_container() {
        return;
    }
    add_session();
    let (dropped, quiet) = start();
    let started = Instant::now();
    drop(dropped);
    assert!(started.elapsed() < Duration::from_secs(1));
    wait_for("the locks to go", || locks().is_empty());
    set_locked(true);
    assert!(quiet.recv_timeout(STILL).is_err());
}

#[test]
#[ignore = "live: needs the logind container"]
fn live_the_end_of_the_bus_ends_the_watch() {
    if !in_the_container() {
        return;
    }
    add_session();
    let (watch, _events) = start();
    assert!(watch.is_running());
    let killed = Command::new("sh").args(["-c", "kill $BUS_PID"]).status();
    assert!(killed.unwrap().success());
    wait_for("the watch's end", || !watch.is_running());
    let why = watch_session(|_| {}).err().unwrap().to_string();
    assert!(why.contains("logind"), "{why}");
}
