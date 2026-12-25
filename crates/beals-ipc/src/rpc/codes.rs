//! The error codes that the apps have in common, for their [`error_codes!`](crate::error_codes). They are on the
//! wire: they never change, and an app's own start at -32006.

/// The daemon is shutting down. [`send_events`](super::send_events) ends subscriptions with it.
pub const SHUTTING_DOWN: i32 = -32001;
/// A subscriber fell behind and lost events. [`send_events`](super::send_events) ends its subscription with it.
pub const LAGGED: i32 = -32002;
/// The daemon failed, and it isn't the client's fault.
pub const INTERNAL: i32 = -32003;
/// The daemon doesn't have this yet.
pub const NOT_AVAILABLE: i32 = -32004;
/// The daemon refused the request; the message says why.
pub const REFUSED: i32 = -32005;
