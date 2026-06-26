//! User types — identity, status, and metadata.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

/// A chat user with identity and presence information.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct User {
    pub id: Uuid,
    pub username: String,
    pub display_name: String,
    pub status: UserStatus,
    pub avatar: Option<String>,
    pub is_typing: bool,
    pub last_seen: DateTime<Utc>,
}

/// Presence status for a user.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum UserStatus {
    Online,
    Away,
    Busy,
    Offline,
}

impl User {
    /// Creates a new user with an auto-generated UUID and current timestamp.
    pub fn new(username: String, display_name: String) -> Self {
        Self {
            id: Uuid::new_v4(),
            username,
            display_name,
            status: UserStatus::Online,
            avatar: None,
            is_typing: false,
            last_seen: Utc::now(),
        }
    }
}
