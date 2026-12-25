//! Windows-only pieces.
#![allow(unsafe_code)]

use interprocess::os::windows::security_descriptor::SecurityDescriptor;
use std::io;

/// Pipe DACL: full access for the user's SID and SYSTEM, nothing else; `P` blocks inherited
/// ACEs. The explicit user SID (rather than `OW`, the owner) matters when the listener runs
/// elevated: its default owner is then BUILTIN\Administrators, which the same user's normal token
/// holds only as deny-only.
pub(crate) fn pipe_sddl(sid: &str) -> String {
    format!("D:P(A;;GA;;;{sid})(A;;GA;;;SY)")
}

pub(crate) fn security_descriptor(sddl: &str) -> io::Result<SecurityDescriptor> {
    let sddl = widestring::U16CString::from_str(sddl).map_err(io::Error::other)?;
    SecurityDescriptor::deserialize(&sddl)
}

// By hand, as in `timed_windows.rs`.
#[link(name = "user32")]
unsafe extern "system" {
    fn AllowSetForegroundWindow(process: u32) -> i32;
}

/// Lets process `pid` take the foreground, if this one may. If it may not, there is nothing to pass on.
pub(crate) fn allow_foreground(pid: u32) {
    // SAFETY: a plain call without pointers; an ID of no process only makes it fail.
    let _ = unsafe { AllowSetForegroundWindow(pid) };
}
