//! Spawning the daemon detached from the client.

use std::io;
use std::path::Path;
use std::process::{Child, Command, Stdio};

use beals_instance::Instance;

/// How the daemon was started.
#[derive(Debug)]
pub enum Started {
    /// A child of this process, which the caller can watch.
    Child(Child),
    /// Started by something else (a scheduled task); there is no child to watch.
    Elsewhere,
}

/// The daemon command line for exactly `instance` (always passed, so an instance named in the
/// environment can't redirect it), with stdio to null and a working directory that isn't the
/// client's (the daemon would keep it busy for its whole life). A relative `exe` with a folder in it
/// is taken from the client's working directory; a bare name is looked up on `PATH`.
#[must_use]
pub fn daemon_command(instance: &Instance, exe: &Path) -> Command {
    // Unix looks a relative path up only after changing to the new working directory.
    let absolute = (exe.components().count() > 1)
        .then(|| std::path::absolute(exe).ok())
        .flatten();
    let exe = absolute.as_deref().unwrap_or(exe);
    let mut cmd = Command::new(exe);
    cmd.arg("--instance")
        .arg(instance.name())
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    match exe.parent().filter(|dir| exe.is_absolute() && dir.is_dir()) {
        Some(dir) => cmd.current_dir(dir),
        None => cmd.current_dir(std::env::temp_dir()),
    };
    cmd
}

/// Spawns `cmd` detached: no console, its own process group, and outside a kill-on-close job
/// the caller may run in when the job allows it. The caller sets stdio and working directory.
///
/// Build a fresh `Command` with [`daemon_command`] for each spawn: on Unix every call adds its
/// `setsid` hook to `cmd`, so spawning the same `Command` twice runs the hook twice, and the
/// second `setsid` fails.
///
/// # Errors
///
/// Fails when the process cannot be spawned.
#[cfg(windows)]
pub fn spawn_detached(cmd: &mut Command) -> io::Result<Child> {
    use std::os::windows::process::CommandExt;
    const DETACHED_PROCESS: u32 = 0x0000_0008;
    const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
    // Outlive a kill-on-close job the client may run in (e.g. under `cargo run`).
    const CREATE_BREAKAWAY_FROM_JOB: u32 = 0x0100_0000;
    let flags = DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP;
    match cmd
        .creation_flags(flags | CREATE_BREAKAWAY_FROM_JOB)
        .spawn()
    {
        // The client's job forbids breakaway: start inside it.
        Err(e) if e.kind() == io::ErrorKind::PermissionDenied => cmd.creation_flags(flags).spawn(),
        spawned => spawned,
    }
}

/// Spawns `cmd` in its own session, so it outlives the client and its terminal.
///
/// Build a fresh `Command` with [`daemon_command`] for each spawn: on Unix every call adds its
/// `setsid` hook to `cmd`, so spawning the same `Command` twice runs the hook twice, and the
/// second `setsid` fails.
///
/// # Errors
///
/// Fails when the process cannot be spawned.
#[cfg(unix)]
pub fn spawn_detached(cmd: &mut Command) -> io::Result<Child> {
    crate::platform::unix::detach(cmd);
    cmd.spawn()
}

/// Runs the scheduled task `task` (`schtasks /run`), for a daemon that must start elevated.
/// Windows only.
///
/// # Errors
///
/// Fails when `schtasks` cannot be run or exits unsuccessfully (for example, no such task).
#[cfg(windows)]
pub fn start_via_task(task: &str) -> io::Result<Started> {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let status = Command::new("schtasks")
        .args(["/run", "/tn", task])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW)
        .status()?;
    if !status.success() {
        return Err(io::Error::other(format!(
            "schtasks /run exited with {status}"
        )));
    }
    Ok(Started::Elsewhere)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn daemon_command_always_passes_the_instance() {
        let inst = Instance::new("work").unwrap();
        let cmd = daemon_command(&inst, Path::new("appd"));
        let args: Vec<_> = cmd.get_args().collect();
        assert_eq!(args, ["--instance", "work"]);
        assert_eq!(cmd.get_current_dir(), Some(std::env::temp_dir().as_path()));
    }

    #[test]
    fn daemon_command_runs_in_the_exe_folder() {
        let dir = tempfile::tempdir().unwrap();
        let exe = dir.path().join("appd");
        let cmd = daemon_command(&Instance::default_instance(), &exe);
        assert_eq!(cmd.get_current_dir(), Some(dir.path()));
    }

    #[test]
    fn a_relative_exe_is_taken_from_the_clients_folder() {
        let cmd = daemon_command(&Instance::default_instance(), Path::new("sub/appd"));
        let want = std::env::current_dir().unwrap().join("sub").join("appd");
        assert_eq!(Path::new(cmd.get_program()), want);
    }

    #[cfg(unix)]
    #[test]
    fn spawn_detached_child_survives_and_is_in_its_own_session() {
        use rustix::process::{Pid, getsid};
        let mut cmd = Command::new("sleep");
        cmd.arg("5");
        let mut child = spawn_detached(&mut cmd).unwrap();
        let pid = Pid::from_raw(child.id() as i32).unwrap();
        let sid = getsid(Some(pid)).unwrap();
        child.kill().unwrap();
        child.wait().unwrap();
        assert_eq!(sid, pid);
    }
}
