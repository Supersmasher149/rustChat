//! WebSocket chat server — TCP listener, client registry, heartbeat, broadcast,
//! and message persistence.
//!
//! The server accepts WebSocket connections on a given address, manages a client
//! registry with duplicate-username detection, broadcasts chat messages via a
//! `tokio::sync::broadcast` channel, and persists messages via the `Storage` trait.
//!
//! ## Heartbeat
//!
//! A background task runs every 15 seconds checking `last_pong` timestamps.
//! Clients inactive for >60 seconds are removed as stale.
//!
//! ## History replay
//!
//! When a client joins, the server sends up to 100 recent messages via the `History`
//! message. The client replays them as `MessageReceived` events, deduplicating by
//! `server_seq`.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Duration;

use chrono::Utc;
use futures::{SinkExt, StreamExt};
use log::{info, warn};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{broadcast, RwLock};
use tokio::time::sleep;
use tokio_tungstenite::accept_async;
use tungstenite::Message;
use uuid::Uuid;

use super::protocol::{ClientMessage, HistoryEntry, ServerMessage, UserInfo};
use super::storage::{InMemoryStorage, Storage};

/// Global monotonically increasing server sequence number for message ordering.
static SERVER_SEQ: AtomicU64 = AtomicU64::new(1);

/// Per-client state tracked by the server.
#[derive(Debug, Clone)]
struct ClientInfo {
    user_id: Uuid,
    username: String,
    /// Timestamp of the last `Pong` received from this client.
    last_pong: chrono::DateTime<chrono::Utc>,
}

type Clients = Arc<RwLock<HashMap<usize, ClientInfo>>>;
type BroadcastTx = broadcast::Sender<String>;

/// Starts the chat server on the given address (e.g. `"0.0.0.0:9001"`)
/// with an in-memory message store.
///
/// This is a convenience wrapper around [`start_server_with_storage`].
pub async fn start_server(addr: &str) -> Result<(), Box<dyn std::error::Error>> {
    let storage = Arc::new(InMemoryStorage::new()) as Arc<dyn Storage>;
    start_server_with_storage(addr, storage).await
}

/// Like [`start_server`] but accepts a custom [`Storage`] backend.
///
/// This function never returns under normal operation — it runs indefinitely
/// accepting new connections.
pub async fn start_server_with_storage(
    addr: &str,
    storage: Arc<dyn Storage>,
) -> Result<(), Box<dyn std::error::Error>> {
    let listener = TcpListener::bind(addr).await?;
    info!("Chat server listening on {}", addr);

    let clients: Clients = Arc::new(RwLock::new(HashMap::new()));
    let (broadcast_tx, _) = broadcast::channel::<String>(1024);
    let broadcast_tx = Arc::new(broadcast_tx);
    let next_id = Arc::new(AtomicU64::new(1));

    // Heartbeat checker task — removes stale clients every 15s
    let clients_hb = clients.clone();
    let bt_hb = broadcast_tx.clone();
    tokio::spawn(async move {
        loop {
            sleep(Duration::from_secs(15)).await;
            let now = Utc::now();
            let mut stale = Vec::new();
            {
                let map = clients_hb.read().await;
                for (id, info) in map.iter() {
                    let elapsed = (now - info.last_pong).num_seconds();
                    if elapsed > 60 {
                        stale.push(*id);
                    }
                }
            }
            for id in stale {
                info!("Removing stale client {}", id);
                let username = {
                    let mut map = clients_hb.write().await;
                    map.remove(&id).map(|c| c.username)
                };
                if let Some(ref name) = username {
                    let sys = format!("System: {} disconnected (stale)", name);
                    broadcast(&bt_hb, &clients_hb, &sys).await;
                    let leave = ServerMessage::UserLeft {
                        username: name.clone(),
                    };
                    if let Ok(text) = serde_json::to_string(&leave) {
                        let _ = bt_hb.send(text);
                    }
                }
            }
        }
    });

    // Accept loop
    loop {
        let (stream, peer) = listener.accept().await?;
        info!("New connection from {}", peer);
        let id = next_id.fetch_add(1, Ordering::SeqCst) as usize;

        let clients_clone = clients.clone();
        let broadcast_clone = broadcast_tx.clone();
        let clients_cleanup = clients.clone();
        let bt_cleanup = broadcast_tx.clone();
        let storage_clone = storage.clone();

        tokio::spawn(async move {
            let username = match handle_client(
                id,
                stream,
                clients_clone.clone(),
                broadcast_clone.clone(),
                storage_clone,
            )
            .await
            {
                Ok(username) => username,
                Err(e) => {
                    warn!("Client {} error: {}", id, e);
                    None
                }
            };
            if let Some(username) = username {
                let mut map = clients_cleanup.write().await;
                map.remove(&id);
                drop(map);
                let sys = format!("System: {} left the chat", username);
                broadcast(&bt_cleanup, &clients_cleanup, &sys).await;
                let leave = ServerMessage::UserLeft {
                    username: username.clone(),
                };
                if let Ok(text) = serde_json::to_string(&leave) {
                    let _ = bt_cleanup.send(text);
                }
            }
        });
    }
}

/// Handles a single client connection through its lifecycle: join → history → message loop → cleanup.
///
/// Returns the username if the client successfully joined, `None` otherwise.
async fn handle_client(
    id: usize,
    stream: TcpStream,
    clients: Clients,
    broadcast_tx: Arc<BroadcastTx>,
    storage: Arc<dyn Storage>,
) -> Result<Option<String>, Box<dyn std::error::Error>> {
    let ws_stream = accept_async(stream).await?;
    let (mut write, mut read) = ws_stream.split();

    let mut rx = broadcast_tx.subscribe();

    let mut client_info: Option<ClientInfo> = None;

    // Wait for join message
    let mut joined = false;
    while !joined {
        tokio::select! {
            msg = read.next() => {
                match msg {
                    Some(Ok(Message::Text(text))) => {
                        let client_msg: ClientMessage = serde_json::from_str(&text)?;
                        match client_msg {
                            ClientMessage::Join { username } => {
                                // Reject duplicate usernames
                                {
                                    let map = clients.read().await;
                                    if map.values().any(|c| c.username == username) {
                                        let err = ServerMessage::Error {
                                            code: "duplicate_username".into(),
                                            message: format!("Username '{}' is already taken", username),
                                        };
                                        let text = serde_json::to_string(&err)?;
                                        let _ = write.send(Message::Text(text.into())).await;
                                        return Ok(None);
                                    }
                                }

                                let user_id = Uuid::new_v4();
                                let info = ClientInfo {
                                    user_id,
                                    username: username.clone(),
                                    last_pong: Utc::now(),
                                };

                                {
                                    let mut map = clients.write().await;
                                    map.insert(id, info.clone());
                                }
                                client_info = Some(info.clone());

                                let user_list = {
                                    let map = clients.read().await;
                                    map.values()
                                        .map(|c| UserInfo {
                                            username: c.username.clone(),
                                            user_id: c.user_id,
                                        })
                                        .collect::<Vec<_>>()
                                };

                                let joined_msg = ServerMessage::Joined {
                                    user_id,
                                    users: user_list,
                                };
                                let text = serde_json::to_string(&joined_msg)?;
                                write.send(Message::Text(text.into())).await?;

                                let sys = format!("System: {} joined the chat", username);
                                broadcast(&broadcast_tx, &clients, &sys).await;

                                let join_broadcast = ServerMessage::UserJoined {
                                    username: username.clone(),
                                };
                                if let Ok(text) = serde_json::to_string(&join_broadcast) {
                                    let _ = broadcast_tx.send(text);
                                }

                                joined = true;
                            }
                            _ => {
                                let err = ServerMessage::Error {
                                    code: "not_joined".into(),
                                    message: "Must join before sending messages".into(),
                                };
                                if let Ok(text) = serde_json::to_string(&err) {
                                    let _ = write.send(Message::Text(text.into())).await;
                                }
                            }
                        }
                    }
                    Some(Ok(Message::Close(_))) => return Ok(None),
                    Some(Ok(Message::Ping(data))) => { let _ = write.send(Message::Pong(data)).await; }
                    Some(Err(e)) => return Err(e.into()),
                    None => return Ok(None),
                    _ => {}
                }
            }
            _ = rx.recv() => {
                // Ignore broadcasts during join phase
            }
        }
    }

    // Send history to the newly joined client
    if let Ok(history) = storage.get_history(100).await {
        if !history.is_empty() {
            let hist_msg = ServerMessage::History { messages: history };
            if let Ok(text) = serde_json::to_string(&hist_msg) {
                let _ = write.send(Message::Text(text.into())).await;
            }
        }
    }

    // Main message loop: read from client AND broadcast channel
    loop {
        tokio::select! {
            msg = read.next() => {
                match msg {
                    Some(Ok(Message::Text(text))) => {
                        let client_msg: ClientMessage = serde_json::from_str(&text)?;
                        if let Some(ref info) = client_info {
                            match client_msg {
                                ClientMessage::Message { content, client_seq: _ } => {
                                    let server_seq = SERVER_SEQ.fetch_add(1, Ordering::SeqCst);
                                    let msg_id = Uuid::new_v4();

                                    let chat_msg = ServerMessage::ChatMessage {
                                        id: msg_id,
                                        sender: info.username.clone(),
                                        content: content.clone(),
                                        timestamp: Utc::now(),
                                        server_seq,
                                    };
                                    if let Ok(text) = serde_json::to_string(&chat_msg) {
                                        let _ = broadcast_tx.send(text);
                                    }

                                    let hist_entry = HistoryEntry {
                                        id: msg_id,
                                        sender: info.username.clone(),
                                        content,
                                        timestamp: Utc::now(),
                                        server_seq,
                                        message_type: "text".into(),
                                    };
                                    if let Err(e) = storage.store_message(hist_entry).await {
                                        warn!("Failed to store message: {}", e);
                                    }
                                }
                                ClientMessage::Pong => {
                                    if let Some(ref mut info) = client_info {
                                        info.last_pong = Utc::now();
                                    }
                                }
                                ClientMessage::Typing => {
                                    let typing_msg = ServerMessage::UserTyping {
                                        username: info.username.clone(),
                                    };
                                    if let Ok(text) = serde_json::to_string(&typing_msg) {
                                        let _ = broadcast_tx.send(text);
                                    }
                                }
                                ClientMessage::Leave => {
                                    return Ok(client_info.map(|c| c.username));
                                }
                                _ => {}
                            }
                        }
                    }
                    Some(Ok(Message::Close(_))) => {
                        return Ok(client_info.map(|c| c.username));
                    }
                    Some(Ok(Message::Ping(data))) => {
                        if let Some(ref mut info) = client_info {
                            info.last_pong = Utc::now();
                        }
                        let _ = write.send(Message::Pong(data)).await;
                    }
                    Some(Ok(Message::Pong(_))) => {
                        if let Some(ref mut info) = client_info {
                            info.last_pong = Utc::now();
                        }
                    }
                    Some(Err(e)) => return Err(e.into()),
                    None => return Ok(client_info.map(|c| c.username)),
                    _ => {}
                }
            }
            broadcast_msg = rx.recv() => {
                match broadcast_msg {
                    Ok(text) => {
                        let _ = write.send(Message::Text(text.into())).await;
                    }
                    Err(_) => {}
                }
            }
        }
    }
}

/// Sends a system message to all connected clients via the broadcast channel.
async fn broadcast(
    broadcast_tx: &Arc<BroadcastTx>,
    _clients: &Clients,
    message: &str,
) {
    let msg = ServerMessage::ChatMessage {
        id: Uuid::new_v4(),
        sender: "System".into(),
        content: message.to_string(),
        timestamp: Utc::now(),
        server_seq: SERVER_SEQ.fetch_add(1, Ordering::SeqCst),
    };
    if let Ok(text) = serde_json::to_string(&msg) {
        let _ = broadcast_tx.send(text);
    }
}
