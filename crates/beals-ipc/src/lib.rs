//! Per-instance local IPC endpoints.

mod bind;
mod connect;
mod endpoint;
mod platform;
#[cfg(feature = "rpc")]
pub mod rpc;
#[cfg(feature = "schema")]
pub mod schema;
#[cfg(all(feature = "rpc", any(test, feature = "testing")))]
pub mod testing;

#[cfg(feature = "tokio")]
pub use bind::{AsyncListener, bind_async};
pub use bind::{Listener, bind};
#[cfg(feature = "tokio")]
pub use connect::{AsyncStream, connect_async};
pub use connect::{CONNECT_TIMEOUT, Stream, connect};
pub use endpoint::{ConnectError, Endpoint};
