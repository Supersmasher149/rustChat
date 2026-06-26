//! WebSocket client task — connection lifecycle, command handling, and event emission.
//!
//! The client runs as a `tokio::spawn` task. It connects to the server,
//! processes `ClientCommand`s from the UI thread, and emits `NetworkEvent`s
//! through a global `OnceLock<mpsc::Sender<NetworkEvent>>`.

use std::sync::OnceLock;
use std::time::Duration;

use futures::{SinkExt, StreamExt};
use log::{info, warn};
use tokio::sync::mpsc;
use tokio::time::{sleep, timeout};
use tokio_tungstenite::connect_async;
use tungstenite::Message;
use uuid::Uuid;

use super::protocol::{ClientMessage, RoomInfo, ServerMessage};

/// Global sender that the `App::subscription` unfold loop reads from.
static EVENT_TX: OnceLock<mpsc::Sender<NetworkEvent>> = OnceLock::new();

/// Events emitted by the client task to the UI thread.
#[derive(Debug, Clone)]
pub enum NetworkEvent {
    Connected { user_id: Uuid, users: Vec<String> },
    Disconnected { reason: String },
    MessageReceived { id: Uuid, sender: String, content: String, server_seq: u64, room_id: Option<Uuid> },
    UserJoined { username: String },
    UserLeft { username: String },
    UserTyping { username: String },
    ServerError { code: String, message: String },
    Reconnecting { attempt: u32 },
    Reconnected,
    HistoryReplayed { count: usize },
    RoomCreated { room_id: Uuid, name: String, created_by: String },
    RoomList { rooms: Vec<RoomInfo> },
    MessageEdited { id: Uuid, new_content: String, edited_at: chrono::DateTime<chrono::Utc>, room_id: Option<Uuid> },
    MessageDeleted { id: Uuid, room_id: Option<Uuid> },
    RoomJoined { room_id: Uuid, participants: Vec<String> },
    UserJoinedRoom { room_id: Uuid, username: String },
    UserLeftRoom { room_id: Uuid, username: String },
    DirectMessageReceived { id: Uuid, sender: String, content: String, server_seq: u64, conversation_id: Uuid },
}

/// A message stored locally while offline.
#[derive(Debug, Clone)]
pub struct QueuedMessage {
    pub content: String,
    pub client_seq: u64,
    pub timestamp: chrono::DateTime<chrono::Utc>,
}

/// Registers the global event sender.
pub fn set_event_sender(tx: mpsc::Sender<NetworkEvent>) {
    let _ = EVENT_TX.set(tx);
}

/// Sends an event to the UI thread via the global `EVENT_TX`.
fn emit(event: NetworkEvent) {
    if let Some(tx) = EVENT_TX.get() {
        let _ = tx.try_send(event);
    }
}

/// Spawns the client connection task on the tokio runtime.
pub fn spawn_connection(
    url: String,
    username: String,
    cmd_rx: mpsc::Receiver<ClientCommand>,
) {
    tokio::spawn(connection_task(url, username, cmd_rx));
}

/// Commands sent from the UI thread to the client task.
#[derive(Debug, Clone)]
pub enum ClientCommand {
    SendMessage { content: String, room_id: Option<Uuid> },
    SendDirectMessage { recipient: String, content: String },
    Disconnect,
    Ping,
    Typing,
    CreateRoom { name: String },
    ListRooms,
}

/// Top-level connection loop.
async fn connection_task(
    url: String,
    username: String,
    mut cmd_rx: mpsc::Receiver<ClientCommand>,
) {
    let mut client_seq: u64 = 0;
    let mut message_queue: Vec<QueuedMessage> = Vec::new();
    let mut connect_attempt: u32 = 0;
    let mut user_id = Uuid::nil();
    let mut server_seq: u64 = 0;

    loop {
        match try_connect(&url, &username, &mut cmd_rx, &mut client_seq, &mut message_queue, &mut connect_attempt, &mut user_id, &mut server_seq).await {
            Ok(()) => {
                info!("Connection task finished cleanly");
                connect_attempt = 0;
            }
            Err(e) => {
                warn!("Connection error: {}", e);
                connect_attempt += 1;
                let delay = backoff_duration(connect_attempt);
                info!("Reconnecting in {:?} (attempt {})", delay, connect_attempt);
                emit(NetworkEvent::Reconnecting { attempt: connect_attempt });
                sleep(delay).await;
            }
        }
    }
}

fn backoff_duration(attempt: u32) -> Duration {
    let secs = match attempt {
        0 => 0,
        1 => 1,
        2 => 2,
        3 => 4,
        4 => 8,
        5 => 16,
        _ => 30,
    };
    Duration::from_secs(secs)
}

async fn try_connect(
    url: &str,
    username: &str,
    cmd_rx: &mut mpsc::Receiver<ClientCommand>,
    client_seq: &mut u64,
    message_queue: &mut Vec<QueuedMessage>,
    connect_attempt: &mut u32,
    user_id: &mut Uuid,
    server_seq: &mut u64,
) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    info!("Connecting to {} as {}", url, username);
    let (ws_stream, _) = connect_async(url).await?;
    info!("WebSocket connected");

    let (mut write, mut read) = ws_stream.split();

    let join_msg = ClientMessage::Join {
        username: username.to_string(),
    };
    let join_text = serde_json::to_string(&join_msg)?;
    write.send(Message::Text(join_text.into())).await?;

    // Wait for join response with 10-second timeout
    let timeout_dur = Duration::from_secs(10);
    let joined = timeout(timeout_dur, async {
        loop {
            match read.next().await {
                Some(Ok(Message::Text(text))) => {
                    let msg: ServerMessage = serde_json::from_str(&text)?;
                    match msg {
                        ServerMessage::Joined { user_id: uid, users } => {
                            return Ok::<_, Box<dyn std::error::Error + Send + Sync>>((uid, users));
                        }
                        ServerMessage::Error { code, message } => {
                            emit(NetworkEvent::ServerError { code, message });
                            return Err("Join rejected".into());
                        }
                        _ => {}
                    }
                }
                Some(Ok(Message::Close(_))) => {
                    return Err("Server closed during join".into());
                }
                Some(Err(e)) => {
                    return Err(e.into());
                }
                None => {
                    return Err("Connection closed during join".into());
                }
                _ => {}
            }
        }
    })
    .await;

    let (uid, users_list) = match joined {
        Ok(Ok(result)) => result,
        Ok(Err(e)) => return Err(e),
        Err(_) => return Err("Timeout waiting for join response".into()),
    };

    *user_id = uid;
    let usernames: Vec<String> = users_list.into_iter().map(|u| u.username).collect();
    emit(NetworkEvent::Connected {
        user_id: uid,
        users: usernames,
    });

    // On reconnect, flush the message queue
    if *connect_attempt > 0 {
        emit(NetworkEvent::Reconnected);
        if !message_queue.is_empty() {
            let count = message_queue.len();
            for qmsg in message_queue.drain(..) {
                *client_seq += 1;
                let msg = ClientMessage::Message {
                    content: qmsg.content,
                    client_seq: qmsg.client_seq,
                    room_id: None,
                };
                let text = serde_json::to_string(&msg)?;
                write.send(Message::Text(text.into())).await?;
            }
            emit(NetworkEvent::HistoryReplayed { count });
        }
    }
    *connect_attempt = 0;

    let mut ping_interval = tokio::time::interval(Duration::from_secs(25));

    // Main message loop
    loop {
        tokio::select! {
            cmd = cmd_rx.recv() => {
                match cmd {
                    Some(ClientCommand::SendMessage { content, room_id }) => {
                        *client_seq += 1;
                        let msg = ClientMessage::Message {
                            content,
                            client_seq: *client_seq,
                            room_id,
                        };
                        let text = serde_json::to_string(&msg)?;
                        if let Err(e) = write.send(Message::Text(text.into())).await {
                            warn!("Failed to send message: {}", e);
                            return Err(e.into());
                        }
                    }
                    Some(ClientCommand::Disconnect) => {
                        let leave_msg = ClientMessage::Leave;
                        let text = serde_json::to_string(&leave_msg)?;
                        let _ = write.send(Message::Text(text.into())).await;
                        info!("Graceful disconnect");
                        return Ok(());
                    }
                    Some(ClientCommand::Ping) => {
                        let pong = ClientMessage::Pong;
                        let text = serde_json::to_string(&pong)?;
                        let _ = write.send(Message::Text(text.into())).await;
                    }
                    Some(ClientCommand::Typing) => {
                        let typing = ClientMessage::Typing;
                        if let Ok(text) = serde_json::to_string(&typing) {
                            let _ = write.send(Message::Text(text.into())).await;
                        }
                    }
                    Some(ClientCommand::CreateRoom { name }) => {
                        let cmd = ClientMessage::CreateRoom { name };
                        if let Ok(text) = serde_json::to_string(&cmd) {
                            let _ = write.send(Message::Text(text.into())).await;
                        }
                    }
                    Some(ClientCommand::ListRooms) => {
                        let cmd = ClientMessage::ListRooms;
                        if let Ok(text) = serde_json::to_string(&cmd) {
                            let _ = write.send(Message::Text(text.into())).await;
                        }
                    }
                    Some(ClientCommand::SendDirectMessage { recipient, content }) => {
                        let msg = ClientMessage::DirectMessage {
                            recipient,
                            content,
                            client_seq: *client_seq,
                        };
                        if let Ok(text) = serde_json::to_string(&msg) {
                            if let Err(e) = write.send(Message::Text(text.into())).await {
                                warn!("Failed to send DM: {}", e);
                            }
                        }
                    }
                    None => {
                        info!("Command channel closed, shutting down");
                        return Ok(());
                    }
                }
            }
            msg = read.next() => {
                match msg {
                    Some(Ok(Message::Text(text))) => {
                        let server_msg: ServerMessage = serde_json::from_str(&text)?;
                        match server_msg {
                            ServerMessage::ChatMessage { id, sender, content, timestamp: _, server_seq: sseq, room_id } => {
                                *server_seq = sseq;
                                emit(NetworkEvent::MessageReceived {
                                    id,
                                    sender,
                                    content,
                                    server_seq: sseq,
                                    room_id,
                                });
                            }
                            ServerMessage::UserJoined { username } => {
                                emit(NetworkEvent::UserJoined { username });
                            }
                            ServerMessage::UserLeft { username } => {
                                emit(NetworkEvent::UserLeft { username });
                            }
                            ServerMessage::Ping => {
                                let pong = ClientMessage::Pong;
                                let text = serde_json::to_string(&pong)?;
                                let _ = write.send(Message::Text(text.into())).await;
                            }
                            ServerMessage::Error { code, message } => {
                                emit(NetworkEvent::ServerError { code, message });
                            }
                            ServerMessage::History { messages } => {
                                let count = messages.len();
                                for entry in &messages {
                                    emit(NetworkEvent::MessageReceived {
                                        id: entry.id,
                                        sender: entry.sender.clone(),
                                        content: entry.content.clone(),
                                        server_seq: entry.server_seq,
                                        room_id: entry.room_id,
                                    });
                                }
                                emit(NetworkEvent::HistoryReplayed { count });
                            }
                            ServerMessage::UserTyping { username } => {
                                emit(NetworkEvent::UserTyping { username });
                            }
                            ServerMessage::RoomCreated { room_id, name, created_by } => {
                                emit(NetworkEvent::RoomCreated { room_id, name, created_by });
                            }
                            ServerMessage::RoomList { rooms } => {
                                emit(NetworkEvent::RoomList { rooms });
                            }
                            ServerMessage::RoomJoined { room_id, participants } => {
                                let names: Vec<String> = participants.into_iter().map(|u| u.username).collect();
                                emit(NetworkEvent::RoomJoined { room_id, participants: names });
                            }
                            ServerMessage::UserJoinedRoom { room_id, username } => {
                                emit(NetworkEvent::UserJoinedRoom { room_id, username });
                            }
                            ServerMessage::UserLeftRoom { room_id, username } => {
                                emit(NetworkEvent::UserLeftRoom { room_id, username });
                            }
                            ServerMessage::MessageEdited { id, new_content, edited_at, room_id } => {
                                emit(NetworkEvent::MessageEdited { id, new_content, edited_at, room_id });
                            }
                            ServerMessage::MessageDeleted { id, room_id } => {
                                emit(NetworkEvent::MessageDeleted { id, room_id });
                            }
                            ServerMessage::DirectMessage { id, sender, content, timestamp: _, server_seq, conversation_id } => {
                                emit(NetworkEvent::DirectMessageReceived { id, sender, content, server_seq, conversation_id });
                            }
                            _ => {}
                        }
                    }
                    Some(Ok(Message::Close(frame))) => {
                        let reason = frame.map(|f| f.reason.to_string()).unwrap_or_default();
                        warn!("Server closed connection: {}", reason);
                        emit(NetworkEvent::Disconnected { reason });
                        return Err("Server closed connection".into());
                    }
                    Some(Ok(Message::Ping(data))) => {
                        let _ = write.send(Message::Pong(data)).await;
                    }
                    Some(Err(e)) => {
                        warn!("WebSocket error: {}", e);
                        emit(NetworkEvent::Disconnected { reason: e.to_string() });
                        return Err(e.into());
                    }
                    None => {
                        warn!("WebSocket stream ended");
                        emit(NetworkEvent::Disconnected { reason: "Stream ended".into() });
                        return Err("Stream ended".into());
                    }
                    _ => {}
                }
            }
            _ = ping_interval.tick() => {
                let ping = ClientMessage::Pong;
                if let Ok(text) = serde_json::to_string(&ping) {
                    let _ = write.send(Message::Text(text.into())).await;
                }
            }
        }
    }
}
