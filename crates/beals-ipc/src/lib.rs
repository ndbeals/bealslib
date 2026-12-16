//! Per-instance local IPC endpoints.

mod bind;
mod endpoint;
mod platform;

#[cfg(feature = "tokio")]
pub use bind::{AsyncListener, bind_async};
pub use bind::{Listener, bind};
pub use endpoint::{ConnectError, Endpoint};
