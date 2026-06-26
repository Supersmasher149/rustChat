//! Centralized state container for the chat application.
//!
//! `ChatState` holds users, rooms, messages, input state, queued offline messages,
//! and deduplication tracking. It is owned by `App` in `lib.rs`.

use std::collections::{HashMap, HashSet};

use uuid::Uuid;

use crate::models::{Message, Room, User};

/// Mutable application state.
///
/// Not all fields are actively used by the current view layer:
/// - `search_query` is stored but no search UI exists
/// - `queued_messages` duplicates `App::queued_messages` in `lib.rs`
/// - `reconnect_attempts` and `is_connected` duplicate state in `App`
pub struct ChatState {
    pub users: HashMap<Uuid, User>,
    pub rooms: Vec<Room>,
    pub active_room_id: Option<Uuid>,
    pub current_user_id: Option<Uuid>,
    pub message_input: String,
    pub search_query: String,
    pub queued_messages: Vec<String>,
    pub last_server_seq: u64,
    pub seen_server_seqs: HashSet<u64>,
    pub reconnect_attempts: u32,
    pub is_connected: bool,
}

impl ChatState {
    pub fn new() -> Self {
        Self {
            users: HashMap::new(),
            rooms: Vec::new(),
            active_room_id: None,
            current_user_id: None,
            message_input: String::new(),
            search_query: String::new(),
            queued_messages: Vec::new(),
            last_server_seq: 0,
            seen_server_seqs: HashSet::new(),
            reconnect_attempts: 0,
            is_connected: false,
        }
    }

    /// Inserts or replaces a user in the user registry.
    pub fn add_or_update_user(&mut self, user: User) {
        self.users.insert(user.id, user);
    }

    /// Removes a user from the registry and from all room participant lists.
    pub fn remove_user(&mut self, user_id: Uuid) {
        self.users.remove(&user_id);
        for room in &mut self.rooms {
            room.participants.retain(|p| p.id != user_id);
        }
    }

    /// Adds a message to the specified room (or the active room if `room_id` is `None`).
    /// Deduplicates via `server_seq` when `message.server_seq > 0`.
    /// Caps per-room history at 500 messages.
    pub fn add_message(&mut self, room_id: Option<Uuid>, message: Message) {
        if let Some(rid) = room_id.or(self.active_room_id) {
            if let Some(room) = self.rooms.iter_mut().find(|r| r.id == rid) {
                if message.server_seq > 0 && !self.seen_server_seqs.insert(message.server_seq) {
                    return;
                }
                room.messages.push(message);
                room.last_message_at = chrono::Utc::now();
                if room.messages.len() > 500 {
                    room.messages.remove(0);
                }
            }
        }
    }

    /// Queues a message for offline delivery.
    pub fn queue_message(&mut self, content: String) {
        self.queued_messages.push(content);
    }

    /// Drains and returns all queued messages.
    pub fn drain_queued_messages(&mut self) -> Vec<String> {
        self.queued_messages.drain(..).collect()
    }

    /// Returns a mutable reference to the active room, if any.
    pub fn get_active_room_mut(&mut self) -> Option<&mut Room> {
        self.active_room_id
            .and_then(|id| self.rooms.iter_mut().find(|r| r.id == id))
    }

    /// Returns a reference to the active room, if any.
    pub fn get_active_room(&self) -> Option<&Room> {
        self.active_room_id
            .and_then(|id| self.rooms.iter().find(|r| r.id == id))
    }

    /// Finds a user by their username.
    pub fn find_user_by_username(&self, username: &str) -> Option<&User> {
        self.users.values().find(|u| u.username == username)
    }

    /// Returns all users except the current user.
    pub fn get_online_users(&self) -> Vec<&User> {
        self.users
            .values()
            .filter(|u| Some(u.id) != self.current_user_id)
            .collect()
    }
}
