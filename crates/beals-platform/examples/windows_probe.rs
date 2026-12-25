//! What `scripts/windows-vm/run.py` runs on a real Windows desktop: it writes what the watches tell to a
//! file, with the time of each line. By hand it is of little use.
//!
//! - `watch <log> <seconds>`: focus, flashes, and the desktop of each window whose title starts with "T-"
//! - `session <log> <seconds> <hold ms>`: session events, keeping each hold for that long
//! - `autostart <log> plain|elevated|start|unregister <name>`: an entry that runs `mark`
//! - `mark <log> <name> …`: that it ran, whether elevated, and in which folder
//! - `activate <log> tap|plain <window handle>`: brings a window to the front 3 s later, with or without the tap of
//!   Alt. By then it has lost what Windows allows a program that has just started
//! - `close <log> <window handle>`
//! - `type <log>`: a text, keys, clicks and the wheel, for whatever is in front
//! - `unelevated <log> <folder>`: `mark` without admin rights, tried until a desktop is there
//! - `monitors <log>`

#[cfg(not(windows))]
fn main() {}

#[cfg(windows)]
fn main() -> Result<(), Box<dyn std::error::Error>> {
    windows_only::main()
}

#[cfg(windows)]
mod windows_only {
    use std::error::Error;
    use std::fs::{File, OpenOptions};
    use std::io::Write;
    use std::sync::{Arc, Mutex};
    use std::thread;
    use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

    use beals_daemon::Autostart;
    use beals_platform::windows::{FactsReader, window_id};
    use beals_platform::{
        Activate, FocusFilter, Input, MouseButton, SessionEvent, activate, app_windows,
        close_window, is_elevated, monitors, send_input, start_unelevated, watch_attention,
        watch_focus, watch_session,
    };

    /// Each line is on the disk before the next one, as the PC may go off at any time.
    #[derive(Clone)]
    struct Log(Arc<Mutex<File>>);

    impl Log {
        fn line(&self, text: &str) {
            let now = SystemTime::now().duration_since(UNIX_EPOCH);
            let mut file = self.0.lock().expect("no writer panics");
            writeln!(file, "{} {text}", now.unwrap_or_default().as_millis())
                .and_then(|()| file.sync_all())
                .expect("the log can be written");
        }
    }

    pub(super) fn main() -> Result<(), Box<dyn Error>> {
        let args: Vec<String> = std::env::args().skip(1).collect();
        let args: Vec<&str> = args.iter().map(String::as_str).collect();
        let [mode, path, rest @ ..] = args.as_slice() else {
            return Err("see the top of this file for the arguments".into());
        };
        let file = OpenOptions::new().create(true).append(true).open(path)?;
        let log = Log(Arc::new(Mutex::new(file)));
        match (*mode, rest) {
            ("watch", [seconds]) => watch(&log, Duration::from_secs(seconds.parse()?)),
            ("session", [seconds, hold]) => session(
                &log,
                Duration::from_secs(seconds.parse()?),
                Duration::from_millis(hold.parse()?),
            ),
            ("autostart", [what, name]) => autostart(&log, path, what, name),
            ("mark", [name, args @ ..]) => {
                log.line(&format!(
                    "{name} ran, elevated {}, {args:?}",
                    is_elevated()?
                ));
                log.line(&format!("in {}", std::env::current_dir()?.display()));
                Ok(())
            }
            ("activate", [tap, window]) => {
                let how = Activate {
                    restore: true,
                    tap_alt: *tap == "tap",
                    wait: Duration::from_secs(1),
                };
                thread::sleep(Duration::from_secs(3));
                let start = Instant::now();
                let done = activate(window_id(window.parse()?), how);
                let ms = start.elapsed().as_millis();
                log.line(&format!("activate {tap} {window}: {done:?} after {ms}"));
                Ok(())
            }
            ("close", [window]) => {
                let done = close_window(window_id(window.parse()?)).map_err(|e| e.kind());
                log.line(&format!("close {window}: {done:?}"));
                Ok(())
            }
            ("type", []) => {
                log.line(&format!("type: {:?}", type_and_click()));
                Ok(())
            }
            ("unelevated", [folder]) => unelevated(&log, path, folder),
            ("monitors", []) => {
                for monitor in monitors()? {
                    log.line(&format!("{monitor:?}"));
                }
                Ok(())
            }
            _ => Err("see the top of this file for the arguments".into()),
        }
    }

    fn watch(log: &Log, time: Duration) -> Result<(), Box<dyn Error>> {
        let to = log.clone();
        let _focus = watch_focus(FocusFilter::All, move |focused| {
            let window = focused.and_then(|f| f.window);
            to.line(&format!("focus {window:?}"));
        })?;
        let to = log.clone();
        let _attention = watch_attention(move |app| to.line(&format!("flash {:?}", app.pid)))?;
        let mut windows = app_windows()?;
        windows.retain(|w| w.title.starts_with("T-"));
        windows.sort_by(|a, b| a.title.cmp(&b.title));
        let mut reader = FactsReader::new();
        let (start, mut last) = (Instant::now(), None);
        log.line("start");
        while start.elapsed() < time {
            let facts = windows.iter().map(|w| reader.facts(w.id).desktop_current);
            let desktops = Some(facts.collect::<Vec<_>>());
            if desktops != last {
                log.line(&format!(
                    "desktops {:?}",
                    desktops.as_deref().unwrap_or_default()
                ));
                last = desktops;
            }
            thread::sleep(Duration::from_millis(50));
        }
        Ok(())
    }

    fn session(log: &Log, time: Duration, hold_for: Duration) -> Result<(), Box<dyn Error>> {
        let to = log.clone();
        let _watch = watch_session(move |event| {
            let (name, hold) = match event {
                SessionEvent::Sleeping(hold) => ("Sleeping", hold),
                SessionEvent::Ending(hold) => ("Ending", hold),
                other => return to.line(&format!("{other:?}")),
            };
            to.line(name);
            let to = to.clone();
            thread::spawn(move || {
                let start = Instant::now();
                while start.elapsed() < hold_for {
                    thread::sleep(Duration::from_millis(100));
                    to.line(&format!("holding {}", start.elapsed().as_millis()));
                }
                to.line("released");
                drop(hold);
            });
        })?;
        log.line("start");
        thread::sleep(time);
        Ok(())
    }

    fn type_and_click() -> std::io::Result<()> {
        let key = |vk, down| Input::Key { vk, down };
        let scan = |code, down| Input::Scan {
            code,
            extended: false,
            down,
        };
        let button = |button, down| Input::Button { button, down };
        let (shift, a, left, b) = (0x2A, 0x1E, 0x25, 0x42);
        send_input(&[
            Input::Text("\u{df}\u{1f39b}\r\n1\t2"),
            scan(shift, true),
            scan(a, true),
            scan(a, false),
            scan(shift, false),
            key(left, true),
            key(left, false),
            key(b, true),
            key(b, false),
            button(MouseButton::Left, true),
            button(MouseButton::Left, false),
            button(MouseButton::Back, true),
            button(MouseButton::Back, false),
            Input::Wheel(-240),
        ])
    }

    fn unelevated(log: &Log, path: &str, folder: &str) -> Result<(), Box<dyn Error>> {
        let args = ["mark", path, "child", "two words", "a\"quote", "", "end\\"];
        let program = std::env::current_exe()?;
        let start = Instant::now();
        let mut last = None;
        while start.elapsed() < Duration::from_secs(30) {
            let done = start_unelevated(&program, &args, folder.as_ref());
            let result = done.as_ref().map(drop).map_err(std::io::Error::kind);
            if last != Some(result) {
                log.line(&format!("unelevated {done:?}"));
                last = Some(result);
            }
            if result != Err(std::io::ErrorKind::NotConnected) {
                break;
            }
            thread::sleep(Duration::from_millis(100));
        }
        Ok(())
    }

    fn autostart(log: &Log, path: &str, what: &str, name: &str) -> Result<(), Box<dyn Error>> {
        let entry = Autostart::new(name);
        let done = match what {
            "start" => entry.start().map(drop),
            "unregister" => entry.unregister(),
            kind => {
                let args = ["mark", path, name, "two words", "a\"quote"];
                entry.register(&std::env::current_exe()?, &args, kind == "elevated")
            }
        };
        let done = done.map_err(|e| e.kind());
        log.line(&format!("{what} {name}: {done:?}"));
        Ok(())
    }
}
