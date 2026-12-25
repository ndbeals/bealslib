//! Per-instance local IPC endpoints.
#![cfg_attr(
    all(feature = "rpc", feature = "schema", feature = "testing"),
    doc = include_str!("../README.md")
)]

mod bind;
mod connect;
mod endpoint;
#[cfg(feature = "rpc")]
pub mod link;
mod message;
mod platform;
#[cfg(feature = "rpc")]
pub mod rpc;
#[cfg(feature = "schema")]
pub mod schema;
#[cfg(all(feature = "rpc", any(test, feature = "testing")))]
pub mod testing;
mod window;

#[cfg(feature = "tokio")]
pub use bind::{AsyncListener, bind_async};
pub use bind::{Listener, bind};
#[cfg(feature = "tokio")]
pub use connect::{AsyncStream, connect_async};
pub use connect::{CONNECT_TIMEOUT, Stream, connect};
pub use endpoint::{ConnectError, Endpoint};
pub use message::{AskError, answer, ask};
pub use window::{Claim, ClaimError, OnlyWindow, SHOW_TIMEOUT, Show, ask_to_front, claim_window};
