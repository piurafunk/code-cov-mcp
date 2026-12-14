//! The code-cov-mcp server application: Laravel Rust wiring around a
//! coverage-reading MCP core.
//!
//! - [`config`] — where the coverage report lives and how large answers may
//!   grow, all from the environment.
//! - [`mcp`] — the JSON-RPC frame handler, its tool implementations, and
//!   the STDIO and HTTP transports.
//! - [`routes`] — the HTTP surface: `POST /api/mcp` and `GET /api/health`.
//! - [`console`] — the `mcp:stdio` console command.

mod app;
pub mod config;
pub mod console;
pub mod mcp;
pub mod routes;

pub use app::configure;
