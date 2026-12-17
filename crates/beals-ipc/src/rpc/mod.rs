//! JSON-RPC 2.0 over `\n`-terminated lines: framing and the server.

#[cfg(test)]
mod capture;
mod client;
mod daemon;
mod framing;
mod server;

pub use client::{Client, LineError, Members, MembersFn, client_over, connect};
pub use daemon::{DaemonInfo, INFO_METHOD, RpcDaemon, RpcDaemonError, SHUTDOWN_METHOD};
pub use framing::{MAX_MESSAGE_BYTES, client_line_codec, line_codec};
pub use server::{Hooks, NoHooks, Outcome, Peer, SUBSCRIPTION_BUFFER, serve};
