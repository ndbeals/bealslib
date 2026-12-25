//! JSON-RPC 2.0 over `\n`-terminated lines: framing and the server.

mod answer;
#[cfg(test)]
mod capture;
mod client;
pub mod codes;
mod daemon;
mod events;
mod framing;
mod server;

pub(crate) use answer::Answer;
pub(crate) use client::CALL;
pub use client::{Client, LineError, Members, MembersFn, client_over, connect};
pub use daemon::{
    DaemonInfo, INFO_METHOD, ProtocolInfo, RpcDaemon, RpcDaemonError, SHUTDOWN_METHOD,
};
pub use events::{EventSource, EventsEnded, send_events};
pub use framing::{MAX_MESSAGE_BYTES, client_line_codec, line_codec};
pub use server::{Hooks, NoHooks, Outcome, Peer, SUBSCRIPTION_BUFFER, serve};
