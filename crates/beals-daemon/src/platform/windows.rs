//! Windows: inspecting and killing a process by PID, for `force_stop`, and autostart entries.

use std::fs::File;
use std::io::{self, Write as _};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::time::SystemTime;

use beals_platform::{Process, windows::io_error};
use windows_registry::{CURRENT_USER, LOCAL_MACHINE};

use super::windows_entry::{failure, run_line, split_run_line, task_found, task_xml, utf16_file};
use crate::spawn::{Started, quiet_command, spawn_detached};

/// A process opened by PID. Its open handle pins the process object, so its PID can't be reused
/// for another process until this is dropped.
pub(crate) struct Proof(Process);

impl Proof {
    /// Opens `pid` for querying and terminating. One we may only query is refused here already, so
    /// it counts as unverified and the kill isn't tried.
    pub(crate) fn open(pid: u32) -> io::Result<Proof> {
        let process = Process::open(pid)?;
        if !process.can_end() {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        Ok(Proof(process))
    }

    /// Full path of the process's executable.
    pub(crate) fn image(&self) -> io::Result<PathBuf> {
        self.0.exe()
    }

    /// When the process was created.
    pub(crate) fn started(&self) -> io::Result<SystemTime> {
        self.0.started()
    }

    /// Ends the process with exit code 1, through the handle that was checked.
    pub(crate) fn kill(self) -> io::Result<()> {
        if self.0.end_if_same(&self.0.exe()?)? {
            Ok(())
        } else {
            Err(io::Error::other("the process's program was renamed"))
        }
    }
}

/// The per-user `Run` key, whose values Explorer starts at sign-in.
const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";

/// A `Run` value, or a scheduled task when `elevated`. `Autostart` has checked what it gets.
pub(crate) fn register_entry(
    name: &str,
    program: &Path,
    args: &[&str],
    elevated: bool,
) -> io::Result<()> {
    let program = program.to_str().ok_or_else(|| {
        let why = format!("{} is not valid Unicode", program.display());
        io::Error::new(io::ErrorKind::InvalidInput, why)
    })?;
    if elevated {
        create_task(name, program, args)?;
        remove_run_value(RUN_KEY, name)
    } else {
        let line = run_line(program, args)?;
        // First: without the rights to do it, everything stays as it was.
        delete_task(name)?;
        set_run_value(RUN_KEY, name, &line)
    }
}

pub(crate) fn unregister_entry(name: &str) -> io::Result<()> {
    let run_value = remove_run_value(RUN_KEY, name);
    delete_task(name).and(run_value)
}

pub(crate) fn entry_registered(name: &str) -> io::Result<bool> {
    Ok(run_value(RUN_KEY, name)?.is_some() || task_exists(name)?)
}

pub(crate) fn start_entry(name: &str) -> io::Result<Started> {
    start_entry_at(RUN_KEY, name)
}

fn start_entry_at(run_key: &str, name: &str) -> io::Result<Started> {
    if task_exists(name)? {
        schtasks("/run", &["/tn", name])?;
        return Ok(Started::Elsewhere);
    }
    let Some(line) = run_value(run_key, name)? else {
        let why = format!("there is no autostart entry {name:?}");
        return Err(io::Error::new(io::ErrorKind::NotFound, why));
    };
    if beals_platform::is_elevated().unwrap_or(true) {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "an elevated process doesn't run a plain autostart entry: any program could have changed it",
        ));
    }
    let (program, args) = split_run_line(&line);
    let mut cmd = quiet_command(Path::new(program));
    cmd.raw_arg(args);
    // Not with its own kind: `NotFound` would read as "no entry".
    let child = spawn_detached(&mut cmd)
        .map_err(|e| io::Error::other(format!("could not start {program}: {e}")))?;
    Ok(Started::Child(child))
}

fn run_value(key: &str, name: &str) -> io::Result<Option<String>> {
    let read = CURRENT_USER.open(key).and_then(|key| key.get_string(name));
    if_there(read)
}

fn set_run_value(key: &str, name: &str, line: &str) -> io::Result<()> {
    let set = CURRENT_USER
        .create(key)
        .and_then(|key| key.set_string(name, line));
    set.map_err(io_error)
}

fn remove_run_value(key: &str, name: &str) -> io::Result<()> {
    let key = CURRENT_USER.options().write().open(key);
    if_there(key.and_then(|key| key.remove_value(name))).map(drop)
}

/// `None` when the key or the value isn't there.
fn if_there<T>(result: windows_registry::Result<T>) -> io::Result<Option<T>> {
    match result.map_err(io_error) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        other => other.map(Some),
    }
}

fn task_exists(name: &str) -> io::Result<bool> {
    let out = run_schtasks(&["/query", "/tn", name, "/hresult"])?;
    task_found(out.status.code(), &out.stderr)
}

/// Fine when there is no such task.
fn delete_task(name: &str) -> io::Result<()> {
    if !task_exists(name)? {
        return Ok(());
    }
    require_elevated("removing")?;
    schtasks("/delete", &["/tn", name, "/f"])
}

/// Replaces a task of the same name.
fn create_task(name: &str, program: &str, args: &[&str]) -> io::Result<()> {
    require_elevated("registering")?;
    let xml = task_xml(&beals_platform::user_id()?, program, args);
    let nanos = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .map_or(0, |since| since.as_nanos());
    // Not the user's temp folder: any program of the user could swap the file before it is read, and
    // choose what runs elevated. A file made here by an administrator is closed to them.
    let path = windows_folder()?.join(format!(
        r"Temp\beals-task-{}-{nanos}.xml",
        std::process::id()
    ));
    let mut file = File::create_new(&path)?;
    let written = file.write_all(&utf16_file(&xml));
    drop(file);
    let created = written.and_then(|()| {
        let path = path.to_str().expect("made from two strings");
        schtasks("/create", &["/tn", name, "/xml", path, "/f"])
    });
    let _ = std::fs::remove_file(&path);
    created
}

fn require_elevated(doing: &str) -> io::Result<()> {
    if beals_platform::is_elevated()? {
        return Ok(());
    }
    Err(io::Error::new(
        io::ErrorKind::PermissionDenied,
        format!(
            "{doing} an elevated autostart entry needs an elevated process (run as administrator)"
        ),
    ))
}

/// Runs `schtasks <action> <args>`, which must succeed.
fn schtasks(action: &str, args: &[&str]) -> io::Result<()> {
    let out = run_schtasks(&[&[action], args].concat())?;
    if out.status.success() {
        return Ok(());
    }
    Err(failure(action, out.status.code(), &out.stderr))
}

/// Runs the system's own `schtasks`, not one found on `PATH`, without a console window. An error is of
/// kind `Other`: its own kind would read as the entry's.
fn run_schtasks(args: &[&str]) -> io::Result<Output> {
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    Command::new(windows_folder()?.join(r"System32\schtasks.exe"))
        .args(args)
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .map_err(|e| io::Error::other(format!("could not run schtasks: {e}")))
}

/// Not from `%SystemRoot%`: the user can set that, also for an elevated process.
fn windows_folder() -> io::Result<PathBuf> {
    let root = LOCAL_MACHINE
        .open(r"SOFTWARE\Microsoft\Windows NT\CurrentVersion")
        .and_then(|key| key.get_string("SystemRoot"))
        .map_err(|e| io::Error::other(format!("could not find the Windows folder: {e}")))?;
    Ok(root.into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Autostart;

    const NAME: &str = "beals-test-autostart";

    /// A key of this test's own under HKCU, removed on drop even when an assertion fails.
    struct ScratchKey(String);

    impl ScratchKey {
        fn new(test: &str) -> Self {
            ScratchKey(format!(
                r"Software\beals-test-{test}-{}",
                std::process::id()
            ))
        }
    }

    impl Drop for ScratchKey {
        fn drop(&mut self) {
            let _ = CURRENT_USER.remove_tree(&self.0);
        }
    }

    #[test]
    fn a_run_value_comes_and_goes() {
        let key = ScratchKey::new("round-trip");
        assert_eq!(run_value(&key.0, NAME).unwrap(), None, "no key");
        remove_run_value(&key.0, NAME).unwrap();
        for line in ["\"first\"", "\"second\" --x"] {
            set_run_value(&key.0, NAME, line).unwrap();
            assert_eq!(run_value(&key.0, NAME).unwrap().as_deref(), Some(line));
        }
        remove_run_value(&key.0, NAME).unwrap();
        assert_eq!(run_value(&key.0, NAME).unwrap(), None, "no value");
        remove_run_value(&key.0, NAME).unwrap();
    }

    /// Asks the real Task Scheduler, which only reads.
    #[test]
    fn no_entry_is_not_a_failure() {
        let key = ScratchKey::new("no-entry");
        assert!(!task_exists(NAME).unwrap());
        let error = start_entry_at(&key.0, NAME).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::NotFound, "{error}");
    }

    #[test]
    fn a_plain_entry_starts_its_program_unless_elevated() {
        let key = ScratchKey::new("start");
        let exe = std::env::current_exe().unwrap();
        // This test program, asked for its list of tests.
        let line = run_line(exe.to_str().unwrap(), &["--list"]).unwrap();
        set_run_value(&key.0, NAME, &line).unwrap();
        match start_entry_at(&key.0, NAME) {
            Ok(Started::Child(mut child)) => assert!(child.wait().unwrap().success()),
            Err(e) if beals_platform::is_elevated().unwrap() => {
                assert_eq!(e.kind(), io::ErrorKind::PermissionDenied);
            }
            other => panic!("{other:?}"),
        }
        set_run_value(&key.0, NAME, r#""X:\no\such.exe""#).unwrap(); // path-ok
        let error = start_entry_at(&key.0, NAME).unwrap_err();
        assert_ne!(error.kind(), io::ErrorKind::NotFound, "{error}");
    }

    /// Changes the user's real autostart entries, all under a name of its own. From an elevated
    /// prompt it also makes a real scheduled task.
    #[test]
    #[ignore = "live: registers real autostart entries (needs BEALS_LIVE_AUTOSTART=1)"]
    fn live_each_kind_of_entry_replaces_the_other() {
        if std::env::var("BEALS_LIVE_AUTOSTART").as_deref() != Ok("1") {
            eprintln!("set BEALS_LIVE_AUTOSTART=1 to run this");
            return;
        }
        struct Cleanup;
        impl Drop for Cleanup {
            fn drop(&mut self) {
                let _ = Autostart::new(NAME).unregister();
            }
        }
        let _cleanup = Cleanup;
        let entry = Autostart::new(NAME);
        let exe = std::env::current_exe().unwrap();
        // Which kinds there are: (plain, elevated).
        let kinds = || {
            (
                run_value(RUN_KEY, NAME).unwrap().is_some(),
                task_exists(NAME).unwrap(),
            )
        };

        entry.register(&exe, &["--list"], false).unwrap();
        assert_eq!(kinds(), (true, false));
        assert!(entry.is_registered().unwrap());
        if beals_platform::is_elevated().unwrap() {
            entry.register(&exe, &["--list"], true).unwrap();
            assert_eq!(kinds(), (false, true));
            assert!(entry.is_registered().unwrap());
            assert!(matches!(entry.start().unwrap(), Started::Elsewhere));
            entry.register(&exe, &["--list"], false).unwrap();
            assert_eq!(kinds(), (true, false));
        } else {
            let error = entry.register(&exe, &["--list"], true).unwrap_err();
            assert_eq!(error.kind(), io::ErrorKind::PermissionDenied);
            assert_eq!(kinds(), (true, false), "still as it was");
        }
        entry.unregister().unwrap();
        assert_eq!(kinds(), (false, false));
        entry.unregister().unwrap();
    }
}
