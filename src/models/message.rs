//! Message types — individual chat messages with metadata.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use uuid::Uuid;

/// A single chat message with full metadata.
///
/// Supports text, system, join, and leave types. Carries both
/// client-side (`client_seq`) and server-assigned (`server_seq`)
/// sequence numbers for ordering and deduplication.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Message {
    pub id: Uuid,
    pub sender_id: Uuid,
    pub sender_username: String,
    pub content: String,
    pub timestamp: DateTime<Utc>,
    pub message_type: MessageType,
    pub client_seq: u64,
    pub server_seq: u64,
    pub edited: bool,
    pub edited_at: Option<DateTime<Utc>>,
    pub deleted: bool,
    pub reactions: HashMap<String, Vec<Uuid>>,
}

/// Categorizes a message for UI rendering.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum MessageType {
    Text,
    System,
    Join,
    Leave,
}

impl Message {
    /// Creates a text message from a user. `client_seq` is the client's local sequence number.
    pub fn text(
        sender_id: Uuid,
        sender_username: String,
        content: impl Into<String>,
        client_seq: u64,
    ) -> Self {
        Self {
            id: Uuid::new_v4(),
            sender_id,
            sender_username,
            content: content.into(),
            timestamp: Utc::now(),
            message_type: MessageType::Text,
            client_seq,
            server_seq: 0,
            edited: false,
            edited_at: None,
            deleted: false,
            reactions: HashMap::new(),
        }
    }

    /// Creates a system message (sender is `Uuid::nil()`, username is "System").
    pub fn system(content: impl Into<String>, server_seq: u64) -> Self {
        Self {
            id: Uuid::new_v4(),
            sender_id: Uuid::nil(),
            sender_username: "System".into(),
            content: content.into(),
            timestamp: Utc::now(),
            message_type: MessageType::System,
            client_seq: 0,
            server_seq,
            edited: false,
            edited_at: None,
            deleted: false,
            reactions: HashMap::new(),
        }
    }

    /// Creates a join/leave notification message.
    pub fn join_leave(
        sender_username: String,
        content: impl Into<String>,
        msg_type: MessageType,
        server_seq: u64,
    ) -> Self {
        Self {
            id: Uuid::new_v4(),
            sender_id: Uuid::nil(),
            sender_username,
            content: content.into(),
            timestamp: Utc::now(),
            message_type: msg_type,
            client_seq: 0,
            server_seq,
            edited: false,
            edited_at: None,
            deleted: false,
            reactions: HashMap::new(),
        }
    }
}
