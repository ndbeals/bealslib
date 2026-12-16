//! Windows-only pieces.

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
