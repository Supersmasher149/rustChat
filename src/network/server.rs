//! WebSocket chat server — TCP listener, client registry, room management, heartbeat,
//! broadcast, and message persistence.
//!
//! The server accepts WebSocket connections on a given address, manages a client
//! registry with duplicate-username detection, supports server-side rooms with
//! participant tracking, broadcasts chat messages, and persists messages via the
//! `Storage` trait.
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

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use chrono::Utc;
use futures::{SinkExt, StreamExt};
use log::{info, warn};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{broadcast, mpsc, RwLock};
use tokio::time::sleep;
use tokio_tungstenite::accept_async;
use tungstenite::Message;
use uuid::Uuid;

use super::protocol::{ClientMessage, HistoryEntry, RoomInfo, ServerMessage, UserInfo};
use super::storage::{InMemoryStorage, Storage};

/// Global monotonically increasing server sequence number for message ordering.
static SERVER_SEQ: AtomicU64 = AtomicU64::new(1);

/// Per-client state tracked by the server.
#[derive(Debug, Clone)]
struct ClientInfo {
    user_id: Uuid,
    username: String,
    last_pong: chrono::DateTime<chrono::Utc>,
}

/// A room managed by the server with participant tracking.
#[derive(Debug, Clone)]
struct ServerRoom {
    id: Uuid,
    name: String,
    #[allow(dead_code)]
    created_by: Uuid,
    participants: HashSet<usize>,
}

type Clients = Arc<RwLock<HashMap<usize, ClientInfo>>>;
type Rooms = Arc<RwLock<HashMap<Uuid, ServerRoom>>>;
type BroadcastTx = broadcast::Sender<String>;
type DmConversations = Arc<RwLock<HashMap<(Uuid, Uuid), Uuid>>>;
type ClientSenders = Arc<RwLock<HashMap<usize, mpsc::UnboundedSender<String>>>>;

/// Token-bucket rate limiter.
///
/// Tracks token count with time-based refill. Use `try_consume` before
/// allowing an action; returns `false` when the bucket is empty.
struct TokenBucket {
    tokens: f64,
    max_tokens: f64,
    refill_rate: f64,
    last_refill: Instant,
}

impl TokenBucket {
    fn new(max_tokens: f64, refill_rate: f64) -> Self {
        Self {
            tokens: max_tokens,
            max_tokens,
            refill_rate,
            last_refill: Instant::now(),
        }
    }

    /// Attempt to consume `count` tokens. Returns `true` if allowed.
    fn try_consume(&mut self, count: f64) -> bool {
        self.refill();
        if self.tokens >= count {
            self.tokens -= count;
            true
        } else {
            false
        }
    }

    fn refill(&mut self) {
        let now = Instant::now();
        let elapsed = now.duration_since(self.last_refill).as_secs_f64();
        self.tokens = (self.tokens + elapsed * self.refill_rate).min(self.max_tokens);
        self.last_refill = now;
    }
}

/// Starts the chat server on the given address (e.g. `"0.0.0.0:9001"`)
/// with an in-memory message store.
pub async fn start_server(addr: &str) -> Result<(), Box<dyn std::error::Error>> {
    let storage = Arc::new(InMemoryStorage::new()) as Arc<dyn Storage>;
    start_server_with_storage(addr, storage).await
}

/// Like [`start_server`] but accepts a custom [`Storage`] backend.
pub async fn start_server_with_storage(
    addr: &str,
    storage: Arc<dyn Storage>,
) -> Result<(), Box<dyn std::error::Error>> {
    let listener = TcpListener::bind(addr).await?;
    info!("Chat server listening on {}", addr);

    let clients: Clients = Arc::new(RwLock::new(HashMap::new()));
    let rooms: Rooms = Arc::new(RwLock::new(HashMap::new()));
    let (broadcast_tx, _) = broadcast::channel::<String>(1024);
    let broadcast_tx = Arc::new(broadcast_tx);
    let next_id = Arc::new(AtomicU64::new(1));
    let dm_conversations: DmConversations = Arc::new(RwLock::new(HashMap::new()));
    let client_senders: ClientSenders = Arc::new(RwLock::new(HashMap::new()));
    let conn_limiters: Arc<RwLock<HashMap<std::net::SocketAddr, TokenBucket>>> =
        Arc::new(RwLock::new(HashMap::new()));

    // Heartbeat checker task
    let clients_hb = clients.clone();
    let bt_hb = broadcast_tx.clone();
    let rooms_hb = rooms.clone();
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
                    let mut rooms_map = rooms_hb.write().await;
                    for room in rooms_map.values_mut() {
                        room.participants.remove(&id);
                    }
                    map.remove(&id).map(|c| c.username)
                };
                if let Some(ref name) = username {
                    let sys = format!("System: {} disconnected (stale)", name);
                    broadcast(&bt_hb, &sys).await;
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

    // Create the default "general" room
    {
        let mut rooms_map = rooms.write().await;
        rooms_map.insert(
            Uuid::nil(),
            ServerRoom {
                id: Uuid::nil(),
                name: "General".into(),
                created_by: Uuid::nil(),
                participants: HashSet::new(),
            },
        );
    }

    // Accept loop
    loop {
        let (stream, peer) = listener.accept().await?;

        // Per-IP connection rate limiting
        {
            let mut limiters = conn_limiters.write().await;
            let limiter = limiters
                .entry(peer)
                .or_insert_with(|| TokenBucket::new(5.0, 0.2));
            if !limiter.try_consume(1.0) {
                warn!("Connection rate limited from {}", peer);
                continue;
            }
        }

        info!("New connection from {}", peer);
        let id = next_id.fetch_add(1, Ordering::SeqCst) as usize;

        let clients_clone = clients.clone();
        let rooms_clone = rooms.clone();
        let broadcast_clone = broadcast_tx.clone();
        let clients_cleanup = clients.clone();
        let rooms_cleanup = rooms.clone();
        let bt_cleanup = broadcast_tx.clone();
        let storage_clone = storage.clone();
        let dm_conversations_clone = dm_conversations.clone();
        let client_senders_clone = client_senders.clone();
        let client_senders_cleanup = client_senders.clone();

        tokio::spawn(async move {
            let username = match handle_client(
                id,
                stream,
                clients_clone.clone(),
                rooms_clone.clone(),
                broadcast_clone.clone(),
                storage_clone,
                dm_conversations_clone.clone(),
                client_senders_clone.clone(),
            )
            .await
            {
                Ok(username) => username,
                Err(e) => {
                    warn!("Client {} error: {}", id, e);
                    None
                }
            };
            {
                let mut senders = client_senders_cleanup.write().await;
                senders.remove(&id);
            }
            if let Some(username) = username {
                let mut map = clients_cleanup.write().await;
                map.remove(&id);
                drop(map);
                let mut rooms_map = rooms_cleanup.write().await;
                for room in rooms_map.values_mut() {
                    room.participants.remove(&id);
                }
                drop(rooms_map);
                let sys = format!("System: {} left the chat", username);
                broadcast(&bt_cleanup, &sys).await;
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
async fn handle_client(
    id: usize,
    stream: TcpStream,
    clients: Clients,
    rooms: Rooms,
    broadcast_tx: Arc<BroadcastTx>,
    storage: Arc<dyn Storage>,
    dm_conversations: DmConversations,
    client_senders: ClientSenders,
) -> Result<Option<String>, Box<dyn std::error::Error>> {
    let ws_stream = accept_async(stream).await?;
    let (mut write, mut read) = ws_stream.split();

    let mut rx = broadcast_tx.subscribe();

    let mut client_info: Option<ClientInfo> = None;

    // Wait for join message
    let mut joined = false;
    let auto_join_room = Uuid::nil();
    while !joined {
        tokio::select! {
            msg = read.next() => {
                match msg {
                    Some(Ok(Message::Text(text))) => {
                        let client_msg: ClientMessage = serde_json::from_str(&text)?;
                        match client_msg {
                            ClientMessage::Join { username } => {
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

                                // Auto-join the general room
                                {
                                    let mut rooms_map = rooms.write().await;
                                    if let Some(room) = rooms_map.get_mut(&Uuid::nil()) {
                                        room.participants.insert(id);
                                    }
                                }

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
                                broadcast(&broadcast_tx, &sys).await;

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
            _ = rx.recv() => {}
        }
    }

    // Register private channel for direct message delivery
    let (dm_tx, mut dm_rx) = mpsc::unbounded_channel::<String>();
    {
        let mut senders = client_senders.write().await;
        senders.insert(id, dm_tx);
    }

    // Send room list
    {
        let rooms_map = rooms.read().await;
        let room_list: Vec<RoomInfo> = rooms_map
            .values()
            .map(|r| RoomInfo {
                room_id: r.id,
                name: r.name.clone(),
                participant_count: r.participants.len(),
            })
            .collect();
        let room_list_msg = ServerMessage::RoomList { rooms: room_list };
        if let Ok(text) = serde_json::to_string(&room_list_msg) {
            let _ = write.send(Message::Text(text.into())).await;
        }
    }

    // Send room-scoped history
    if let Ok(history) = storage.get_room_history(auto_join_room, 100).await {
        if !history.is_empty() {
            let hist_msg = ServerMessage::History { messages: history };
            if let Ok(text) = serde_json::to_string(&hist_msg) {
                let _ = write.send(Message::Text(text.into())).await;
            }
        }
    }

    // Per-client message rate limiter: 30/min burst 10
    let mut msg_limiter = TokenBucket::new(10.0, 0.5);

    // Main message loop
    loop {
        tokio::select! {
            msg = read.next() => {
                match msg {
                    Some(Ok(Message::Text(text))) => {
                        let client_msg: ClientMessage = serde_json::from_str(&text)?;
                        if let Some(ref info) = client_info {
                            // Rate-limited actions
                            let needs_rate_limit = matches!(
                                client_msg,
                                ClientMessage::Message { .. } | ClientMessage::CreateRoom { .. }
                            );
                            if needs_rate_limit && !msg_limiter.try_consume(1.0) {
                                let err = ServerMessage::Error {
                                    code: "rate_limited".into(),
                                    message: "Too many requests. Please slow down.".into(),
                                };
                                if let Ok(text) = serde_json::to_string(&err) {
                                    let _ = write.send(Message::Text(text.into())).await;
                                }
                                continue;
                            }

                            match client_msg {
                                ClientMessage::Message { content, client_seq: _, room_id } => {
                                    let room_target = room_id.unwrap_or(Uuid::nil());
                                    let server_seq = SERVER_SEQ.fetch_add(1, Ordering::SeqCst);
                                    let msg_id = Uuid::new_v4();

                                    let chat_msg = ServerMessage::ChatMessage {
                                        id: msg_id,
                                        sender: info.username.clone(),
                                        content: content.clone(),
                                        timestamp: Utc::now(),
                                        server_seq,
                                        room_id: Some(room_target),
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
                                        room_id: Some(room_target),
                                    };
                                    if let Err(e) = storage.store_message(hist_entry).await {
                                        warn!("Failed to store message: {}", e);
                                    }
                                }
                                ClientMessage::CreateRoom { name } => {
                                    let room_id = Uuid::new_v4();
                                    let room = ServerRoom {
                                        id: room_id,
                                        name: name.clone(),
                                        created_by: info.user_id,
                                        participants: {
                                            let mut p = HashSet::new();
                                            p.insert(id);
                                            p
                                        },
                                    };
                                    {
                                        let mut rooms_map = rooms.write().await;
                                        rooms_map.insert(room_id, room);
                                    }
                                    let created = ServerMessage::RoomCreated {
                                        room_id,
                                        name: name.clone(),
                                        created_by: info.username.clone(),
                                    };
                                    if let Ok(text) = serde_json::to_string(&created) {
                                        let _ = broadcast_tx.send(text);
                                    }
                                    let joined_msg = ServerMessage::RoomJoined {
                                        room_id,
                                        participants: vec![UserInfo {
                                            username: info.username.clone(),
                                            user_id: info.user_id,
                                        }],
                                    };
                                    if let Ok(text) = serde_json::to_string(&joined_msg) {
                                        let _ = write.send(Message::Text(text.into())).await;
                                    }
                                }
                                ClientMessage::JoinRoom { room_id } => {
                                    let mut rooms_map = rooms.write().await;
                                    if let Some(room) = rooms_map.get_mut(&room_id) {
                                        room.participants.insert(id);
                                        let participants = {
                                            let map = clients.read().await;
                                            room.participants.iter()
                                                .filter_map(|pid| map.get(pid).map(|c| UserInfo {
                                                    username: c.username.clone(),
                                                    user_id: c.user_id,
                                                }))
                                                .collect::<Vec<_>>()
                                        };
                                        let joined = ServerMessage::RoomJoined {
                                            room_id,
                                            participants,
                                        };
                                        if let Ok(text) = serde_json::to_string(&joined) {
                                            let _ = write.send(Message::Text(text.into())).await;
                                        }
                                        let join_notice = ServerMessage::UserJoinedRoom {
                                            room_id,
                                            username: info.username.clone(),
                                        };
                                        if let Ok(text) = serde_json::to_string(&join_notice) {
                                            let _ = broadcast_tx.send(text);
                                        }
                                    } else {
                                        let err = ServerMessage::Error {
                                            code: "room_not_found".into(),
                                            message: format!("Room {} not found", room_id),
                                        };
                                        if let Ok(text) = serde_json::to_string(&err) {
                                            let _ = write.send(Message::Text(text.into())).await;
                                        }
                                    }
                                }
                                ClientMessage::LeaveRoom { room_id } => {
                                    let mut rooms_map = rooms.write().await;
                                    if let Some(room) = rooms_map.get_mut(&room_id) {
                                        room.participants.remove(&id);
                                    }
                                    let leave_notice = ServerMessage::UserLeftRoom {
                                        room_id,
                                        username: info.username.clone(),
                                    };
                                    if let Ok(text) = serde_json::to_string(&leave_notice) {
                                        let _ = broadcast_tx.send(text);
                                    }
                                }
                                ClientMessage::ListRooms => {
                                    let rooms_map = rooms.read().await;
                                    let room_list: Vec<RoomInfo> = rooms_map
                                        .values()
                                        .map(|r| RoomInfo {
                                            room_id: r.id,
                                            name: r.name.clone(),
                                            participant_count: r.participants.len(),
                                        })
                                        .collect();
                                    let list_msg = ServerMessage::RoomList { rooms: room_list };
                                    if let Ok(text) = serde_json::to_string(&list_msg) {
                                        let _ = write.send(Message::Text(text.into())).await;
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
                                ClientMessage::EditMessage { id, new_content } => {
                                    let edited = ServerMessage::MessageEdited {
                                        id,
                                        new_content,
                                        edited_at: Utc::now(),
                                        room_id: None,
                                    };
                                    if let Ok(text) = serde_json::to_string(&edited) {
                                        let _ = broadcast_tx.send(text);
                                    }
                                }
                                ClientMessage::DeleteMessage { id } => {
                                    let deleted = ServerMessage::MessageDeleted {
                                        id,
                                        room_id: None,
                                    };
                                    if let Ok(text) = serde_json::to_string(&deleted) {
                                        let _ = broadcast_tx.send(text);
                                    }
                                }
                                ClientMessage::DirectMessage { recipient, content, client_seq: _ } => {
                                    let server_seq = SERVER_SEQ.fetch_add(1, Ordering::SeqCst);
                                    let msg_id = Uuid::new_v4();

                                    // Find recipient's user_id and username
                                    let recipient_info = {
                                        let map = clients.read().await;
                                        map.values()
                                            .find(|c| c.username == recipient)
                                            .map(|c| (c.user_id, c.username.clone()))
                                    };

                                    match recipient_info {
                                        Some((recipient_id, _)) => {
                                            let conversation_id = {
                                                let mut convs = dm_conversations.write().await;
                                                let key = if info.user_id < recipient_id {
                                                    (info.user_id, recipient_id)
                                                } else {
                                                    (recipient_id, info.user_id)
                                                };
                                                *convs.entry(key).or_insert_with(|| Uuid::new_v4())
                                            };

                                            let dm_msg = ServerMessage::DirectMessage {
                                                id: msg_id,
                                                sender: info.username.clone(),
                                                content: content.clone(),
                                                timestamp: Utc::now(),
                                                server_seq,
                                                conversation_id,
                                            };
                                            if let Ok(text) = serde_json::to_string(&dm_msg) {
                                                // Deliver privately to sender (for conversation_id reconciliation)
                                                // and recipient (private delivery), not broadcast to all.
                                                let senders = client_senders.read().await;
                                                if let Some(tx) = senders.get(&id) {
                                                    let _ = tx.send(text.clone());
                                                }
                                                let recipient_cid = {
                                                    let map = clients.read().await;
                                                    map.iter()
                                                        .find(|(_, info)| info.username == recipient)
                                                        .map(|(cid, _)| *cid)
                                                };
                                                if let Some(cid) = recipient_cid {
                                                    if let Some(tx) = senders.get(&cid) {
                                                        let _ = tx.send(text);
                                                    }
                                                }
                                            }
                                        }
                                        None => {
                                            let err = ServerMessage::Error {
                                                code: "user_not_found".into(),
                                                message: format!("User '{}' is not online", recipient),
                                            };
                                            if let Ok(text) = serde_json::to_string(&err) {
                                                let _ = write.send(Message::Text(text.into())).await;
                                            }
                                        }
                                    }
                                }
                                ClientMessage::Leave => {
                                    return Ok(client_info.map(|c| c.username));
                                }
                                ClientMessage::Join { .. } => {
                                    let err = ServerMessage::Error {
                                        code: "already_joined".into(),
                                        message: "Already joined".into(),
                                    };
                                    if let Ok(text) = serde_json::to_string(&err) {
                                        let _ = write.send(Message::Text(text.into())).await;
                                    }
                                }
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
            dm_msg = dm_rx.recv() => {
                if let Some(text) = dm_msg {
                    let _ = write.send(Message::Text(text.into())).await;
                }
            }
        }
    }
}

/// Sends a system message to all connected clients via the broadcast channel.
async fn broadcast(broadcast_tx: &Arc<BroadcastTx>, message: &str) {
    let msg = ServerMessage::ChatMessage {
        id: Uuid::new_v4(),
        sender: "System".into(),
        content: message.to_string(),
        timestamp: Utc::now(),
        server_seq: SERVER_SEQ.fetch_add(1, Ordering::SeqCst),
        room_id: Some(Uuid::nil()),
    };
    if let Ok(text) = serde_json::to_string(&msg) {
        let _ = broadcast_tx.send(text);
    }
}
