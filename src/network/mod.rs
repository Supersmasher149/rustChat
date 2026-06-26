//! Network layer — WebSocket client, server, and protocol definitions.
//!
//! The client (`client`) and server (`server`) are independent modules;
//! they both use `protocol` for serialization but do not share logic.

pub mod client;
pub mod protocol;
pub mod server;
pub mod storage;
