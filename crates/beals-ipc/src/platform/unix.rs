//! Unix-only pieces.

use interprocess::local_socket::traits::StreamCommon;
use std::io;

/// The effective uid of the process at the other end of `stream`, as of its `connect`, or
/// its `listen` when that end is the server.
pub(crate) fn peer_uid(stream: &impl StreamCommon) -> io::Result<u32> {
    stream
        .peer_creds()?
        .euid()
        .ok_or_else(|| io::Error::other("the peer's user id is unknown"))
}
