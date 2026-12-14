//! The MCP transports: thin adapters from JSON-RPC frames to the shared
//! coverage tools.
//!
//! The protocol logic in [`handler`] is pure — one frame in, at most one
//! response frame out — so it is tested without a live client. [`stdio`] is
//! the part that touches the process streams, and it keeps stdout reserved
//! for MCP frames alone; everything else goes to stderr. [`http`] is the
//! stateless Streamable HTTP transport: JSON-only POSTs, no sessions, no
//! streaming.

mod handler;
pub mod http;
pub mod stdio;
pub mod tool;
pub mod tools;

pub use stdio::{serve, serve_process};
