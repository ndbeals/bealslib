//! JSON-RPC 2.0 over `\n`-terminated lines: framing and the server.

mod client;
mod framing;
mod server;

pub use client::{Client, LineError, Members, MembersFn, client_over, connect};
pub use framing::{MAX_MESSAGE_BYTES, client_line_codec, line_codec};
pub use server::{Hooks, NoHooks, Outcome, Peer, SUBSCRIPTION_BUFFER, serve};
