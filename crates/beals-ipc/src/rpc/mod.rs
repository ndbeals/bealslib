//! JSON-RPC 2.0 over `\n`-terminated lines: framing and the server.

mod framing;
mod server;

pub use framing::{MAX_MESSAGE_BYTES, client_line_codec, line_codec};
pub use server::{Hooks, NoHooks, Outcome, Peer, SUBSCRIPTION_BUFFER, serve};
