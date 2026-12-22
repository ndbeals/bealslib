//! Console output for a program that may have been built without a console.

use crate::platform;

/// Lets a program built with `windows_subsystem = "windows"` (so that starting it never flashes a
/// console window) show its logs, help and errors in the terminal it was run from, and get its
/// Ctrl+C. Call it first in `main`. On other OSes it does nothing: output works there already.
///
/// On Windows it attaches to the parent process's console when stderr is missing (a plain launch
/// from an interactive shell) or is itself a console (inherited, e.g. under `cargo run` or a batch
/// file). Failure (no parent console) is ignored: output then goes nowhere, as for any GUI program.
///
/// Stderr redirected to a pipe, file or `NUL` (e.g. the client starting the daemon detached)
/// means nobody is watching a console: attaching would only tie the daemon's life to it, since
/// closing a console ends every process attached to it.
pub fn attach_parent_console() {
    platform::attach_parent_console();
}
