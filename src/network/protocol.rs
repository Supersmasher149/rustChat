//! WebSocket protocol message types — JSON-tagged enums for client/server communication.
//!
//! Both `ClientMessage` and `ServerMessage` use `#[serde(tag = "type")]` for
//! tagged union serialization. The `type` field determines the variant.
//!
//! # Room fields
//!
//! `room_id` is `Option<Uuid>` with `#[serde(default)]` on message variants to
//! maintain backward compatibility with clients that predate room support.
//! When `room_id` is `None`, the message is routed to the "general" room (global).

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

/// Messages sent from the client to the server.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type")]
pub enum ClientMessage {
    #[serde(rename = "join")]
    Join { username: String },
    #[serde(rename = "leave")]
    Leave,
    #[serde(rename = "message")]
    Message {
        content: String,
        client_seq: u64,
        #[serde(default)]
        room_id: Option<Uuid>,
    },
    #[serde(rename = "pong")]
    Pong,
    #[serde(rename = "typing")]
    Typing,
    #[serde(rename = "create_room")]
    CreateRoom { name: String },
    #[serde(rename = "join_room")]
    JoinRoom { room_id: Uuid },
    #[serde(rename = "leave_room")]
    LeaveRoom { room_id: Uuid },
    #[serde(rename = "list_rooms")]
    ListRooms,
    #[serde(rename = "edit_message")]
    EditMessage { id: Uuid, new_content: String },
    #[serde(rename = "delete_message")]
    DeleteMessage { id: Uuid },
    #[serde(rename = "direct_message")]
    DirectMessage { recipient: String, content: String, client_seq: u64 },
}

/// Describes a connected user (returned in `Joined`).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UserInfo {
    pub username: String,
    pub user_id: Uuid,
}

/// Describes a room for listing purposes.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RoomInfo {
    pub room_id: Uuid,
    pub name: String,
    pub participant_count: usize,
}

/// A single replayed history entry.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HistoryEntry {
    pub id: Uuid,
    pub sender: String,
    pub content: String,
    pub timestamp: DateTime<Utc>,
    pub server_seq: u64,
    pub message_type: String,
    #[serde(default)]
    pub room_id: Option<Uuid>,
}

/// Messages sent from the server to the client.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type")]
pub enum ServerMessage {
    #[serde(rename = "joined")]
    Joined {
        user_id: Uuid,
        users: Vec<UserInfo>,
    },
    #[serde(rename = "user_joined")]
    UserJoined { username: String },
    #[serde(rename = "user_left")]
    UserLeft { username: String },
    #[serde(rename = "message")]
    ChatMessage {
        id: Uuid,
        sender: String,
        content: String,
        timestamp: DateTime<Utc>,
        server_seq: u64,
        #[serde(default)]
        room_id: Option<Uuid>,
    },
    #[serde(rename = "error")]
    Error { code: String, message: String },
    #[serde(rename = "ping")]
    Ping,
    #[serde(rename = "history")]
    History { messages: Vec<HistoryEntry> },
    #[serde(rename = "typing")]
    UserTyping { username: String },
    #[serde(rename = "room_created")]
    RoomCreated {
        room_id: Uuid,
        name: String,
        created_by: String,
    },
    #[serde(rename = "room_list")]
    RoomList { rooms: Vec<RoomInfo> },
    #[serde(rename = "room_joined")]
    RoomJoined {
        room_id: Uuid,
        participants: Vec<UserInfo>,
    },
    #[serde(rename = "user_joined_room")]
    UserJoinedRoom { room_id: Uuid, username: String },
    #[serde(rename = "user_left_room")]
    UserLeftRoom { room_id: Uuid, username: String },
    #[serde(rename = "message_edited")]
    MessageEdited {
        id: Uuid,
        new_content: String,
        edited_at: DateTime<Utc>,
        #[serde(default)]
        room_id: Option<Uuid>,
    },
    #[serde(rename = "message_deleted")]
    MessageDeleted {
        id: Uuid,
        #[serde(default)]
        room_id: Option<Uuid>,
    },
    #[serde(rename = "direct_message")]
    DirectMessage {
        id: Uuid,
        sender: String,
        content: String,
        timestamp: DateTime<Utc>,
        server_seq: u64,
        conversation_id: Uuid,
    },
}
