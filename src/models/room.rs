//! Room types — channels and direct message conversations.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use super::message::Message;
use super::user::User;

/// Distinguishes a multi-user channel from a one-to-one direct message.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum RoomType {
    Channel,
    DirectMessage,
}

/// A chat room that holds messages and participant metadata.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Room {
    pub id: Uuid,
    pub name: String,
    pub room_type: RoomType,
    pub participants: Vec<User>,
    pub messages: Vec<Message>,
    pub created_at: DateTime<Utc>,
    pub last_message_at: DateTime<Utc>,
    pub unread: usize,
}

impl Room {
    /// Creates a new channel with a single creator as the initial participant.
    pub fn channel(name: impl Into<String>, creator: User) -> Self {
        let now = Utc::now();
        Self {
            id: Uuid::new_v4(),
            name: name.into(),
            room_type: RoomType::Channel,
            participants: vec![creator],
            messages: Vec::new(),
            created_at: now,
            last_message_at: now,
            unread: 0,
        }
    }

    /// Creates a direct message room between two users.
    /// The room name is formatted as `"User1 & User2"`.
    pub fn direct_message(user1: User, user2: User) -> Self {
        let now = Utc::now();
        let name = format!("{} & {}", user1.display_name, user2.display_name);
        Self {
            id: Uuid::new_v4(),
            name,
            room_type: RoomType::DirectMessage,
            participants: vec![user1, user2],
            messages: Vec::new(),
            created_at: now,
            last_message_at: now,
            unread: 0,
        }
    }
}
