//! Message storage abstraction — `Storage` trait with an in-memory implementation.
//!
//! The `Storage` trait decouples message persistence from the server's connection
//! handling. `InMemoryStorage` implements the trait in-process (no I/O), suitable
//! for development and single-instance deployments.

use async_trait::async_trait;
use tokio::sync::RwLock;
use uuid::Uuid;

use super::protocol::HistoryEntry;

/// Maximum number of messages retained in memory.
const MAX_MESSAGES: usize = 10_000;

/// Message persistence backend.
///
/// Implementations must be `Send + Sync` so they can be shared across
/// async tasks via `Arc<dyn Storage>`.
#[async_trait]
pub trait Storage: Send + Sync {
    /// Persists a single chat message.
    async fn store_message(&self, entry: HistoryEntry) -> Result<(), Box<dyn std::error::Error + Send>>;

    /// Returns the most recent `limit` messages, ordered by recency.
    async fn get_history(&self, limit: usize) -> Result<Vec<HistoryEntry>, Box<dyn std::error::Error + Send>>;

    /// Returns the most recent `limit` messages for a specific room.
    async fn get_room_history(
        &self,
        room_id: Uuid,
        limit: usize,
    ) -> Result<Vec<HistoryEntry>, Box<dyn std::error::Error + Send>>;
}

/// In-memory message store backed by a `Vec<HistoryEntry>` behind a `RwLock`.
///
/// Retains up to `MAX_MESSAGES` (10 000) entries, dropping the oldest
/// when the cap is reached.
pub struct InMemoryStorage {
    messages: RwLock<Vec<HistoryEntry>>,
}

impl InMemoryStorage {
    pub fn new() -> Self {
        Self {
            messages: RwLock::new(Vec::with_capacity(1024)),
        }
    }
}

impl Default for InMemoryStorage {
    fn default() -> Self {
        Self::new()
    }
}

#[async_trait]
impl Storage for InMemoryStorage {
    async fn store_message(&self, entry: HistoryEntry) -> Result<(), Box<dyn std::error::Error + Send>> {
        let mut msgs = self.messages.write().await;
        if msgs.len() >= MAX_MESSAGES {
            msgs.remove(0);
        }
        msgs.push(entry);
        Ok(())
    }

    async fn get_history(&self, limit: usize) -> Result<Vec<HistoryEntry>, Box<dyn std::error::Error + Send>> {
        let msgs = self.messages.read().await;
        let len = msgs.len();
        let start = if len > limit { len - limit } else { 0 };
        Ok(msgs[start..].to_vec())
    }

    async fn get_room_history(
        &self,
        room_id: Uuid,
        limit: usize,
    ) -> Result<Vec<HistoryEntry>, Box<dyn std::error::Error + Send>> {
        let msgs = self.messages.read().await;
        let mut room_msgs: Vec<_> = msgs
            .iter()
            .filter(|m| m.room_id == Some(room_id) || m.room_id.is_none())
            .rev()
            .take(limit)
            .cloned()
            .collect();
        room_msgs.reverse();
        Ok(room_msgs)
    }
}
