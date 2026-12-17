//! A stand-in daemon for the lifecycle tests: `beals-test-daemon --instance <name>
//! [--exit-after-lock <ms>] [--act-for-invoker]`.
//!
//! It takes the instance lock (exit 3 when held), listens on a loopback port written to
//! `<instance_dir>/beals-test-daemon.port`, answers `protocol` with `0.1.0` and, on `shutdown`,
//! replies `ok`, releases the lock and exits. With `--exit-after-lock <ms>` it instead holds the lock
//! that long without listening, then exits.

use std::error::Error;
use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::process::ExitCode;
use std::time::Duration;

use beals_daemon::EXIT_ALREADY_RUNNING;
use beals_files::{Fs, RealFs};
use beals_instance::{ActFor, App, Home, Instance, LockError, acquire};

const STEM: &str = "beals-test-daemon";
const PORT_FILE: &str = "beals-test-daemon.port";

fn main() -> Result<ExitCode, Box<dyn Error>> {
    let mut instance = None;
    let mut exit_after_lock = None;
    let mut invoker = false;
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--instance" => instance = args.next(),
            "--exit-after-lock" => {
                exit_after_lock = Some(args.next().ok_or("missing ms")?.parse::<u64>()?);
            }
            "--act-for-invoker" => invoker = true,
            other => return Err(format!("unknown argument {other}").into()),
        }
    }
    let instance = Instance::new(&instance.ok_or("missing --instance")?)?;
    let mut app = App::new("beals-test-daemon", "beals-test", "BEALS_TEST");
    if invoker {
        app.act_for = ActFor::Invoker;
    }
    // Acting for a user works in the account's real folders, which is what that test checks; any
    // other run stays in the temp folder the lifecycle tests also use.
    let home = if invoker {
        Home::new(app)?
    } else {
        Home::at(app, &std::env::temp_dir().join("beals-test-daemon"))?
    };
    let paths = home.paths(&instance)?;
    let lock = match acquire(&paths, STEM) {
        Ok(lock) => lock,
        Err(LockError::AlreadyRunning { .. }) => {
            return Ok(ExitCode::from(u8::try_from(EXIT_ALREADY_RUNNING)?));
        }
        Err(e) => return Err(e.into()),
    };
    if let Some(ms) = exit_after_lock {
        std::thread::sleep(Duration::from_millis(ms));
        return Ok(ExitCode::SUCCESS);
    }
    // Acting for a user, RealFs follows none of their symlinks (see RealFs::with_owner).
    let fs = RealFs::new("test").with_owner(home.owner());
    if invoker {
        fs.create_dir(home.config_base(), false)?;
        fs.replace(
            &home.config_base().join("saved.toml"),
            None,
            Some(b"saved = true\n"),
            false,
        )?;
    }
    let listener = TcpListener::bind("127.0.0.1:0")?;
    let port_file = paths.instance_dir.join(PORT_FILE);
    fs.remove(&port_file)?; // a stale one from a daemon that was killed
    fs.write_new(
        &port_file,
        listener.local_addr()?.port().to_string().as_bytes(),
        false,
    )?;
    // One connection at a time is enough: the tests open one per request.
    for stream in listener.incoming() {
        if serve(stream?)? {
            break;
        }
    }
    let _ = fs.remove(&port_file);
    drop(lock);
    Ok(ExitCode::SUCCESS)
}

/// Answers the lines of one connection; `true` once told to shut down.
fn serve(stream: TcpStream) -> std::io::Result<bool> {
    let mut out = stream.try_clone()?;
    for line in BufReader::new(stream).lines() {
        match line?.trim() {
            "protocol" => writeln!(out, "0.1.0")?,
            "shutdown" => {
                writeln!(out, "ok")?;
                out.flush()?;
                return Ok(true);
            }
            other => writeln!(out, "error unknown request {other}")?,
        }
    }
    Ok(false)
}
