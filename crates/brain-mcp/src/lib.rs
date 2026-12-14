//! Standards-compliant Model Context Protocol (MCP) stdio server for `brain`.
//!
//! Exposes typed memory, context assembly, checkpoint, handoff, revision, and conflict
//! inspection tools over newline-delimited JSON-RPC 2.0 stdio transport.

pub mod schema;
pub mod server;

pub use server::{McpServer, McpServerConfig};
