//! State management and network bridge.
//!
//! `state::ChatState` is the centralized mutable state container used by `App`.
//! `network::NetworkBridge` is an unused wrapper around the client network layer.

pub mod network;
pub mod state;
