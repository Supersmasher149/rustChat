//! Core application module — defines the `App` struct, message routing, and Iced
//! `Application` trait implementation.

pub mod handlers;
pub mod models;
pub mod network;
pub mod utils;
pub mod views;

use std::collections::{HashMap, HashSet, VecDeque};

use iced::{widget::text, Command, Element, Length, Subscription};
use tokio::sync::mpsc;
use uuid::Uuid;

use models::*;
use network::client::NetworkEvent;
use network::protocol::RoomInfo;
use views::{chat_window, login, sidebar};

/// All possible messages that drive the application's update loop.
#[derive(Debug, Clone)]
pub enum AppMessage {
    LoginUsernameChanged(String),
    Login,
    SwitchToLogin,
    SelectRoom(Uuid),
    CreateRoom(String),
    MessageInputChanged(String),
    SendMessage,
    TypingTick,
    NetworkEvent(NetworkEvent),
    Connected { user_id: Uuid, users: Vec<String> },
    Disconnected(String),
    Reconnecting(u32),
    Reconnected,
    MessageReceived { id: Uuid, sender: String, content: String, server_seq: u64, room_id: Option<Uuid> },
    UserJoined(String),
    UserLeft(String),
    UserTyping(String),
    ServerError(String, String),
    HistoryReplayed(usize),
    FlushQueue,
    Tick,
    RoomCreated { room_id: Uuid, name: String, created_by: String },
    RoomList { rooms: Vec<RoomInfo> },
    RoomJoined { room_id: Uuid, participants: Vec<String> },
    UserJoinedRoom { room_id: Uuid, username: String },
    UserLeftRoom { room_id: Uuid, username: String },
    MessageEdited { id: Uuid, new_content: String, edited_at: chrono::DateTime<chrono::Utc>, room_id: Option<Uuid> },
    MessageDeleted { id: Uuid, room_id: Option<Uuid> },
    OpenDirectMessage { recipient: String },
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum View {
    Login,
    Chat,
}

/// Application root — implements `iced::Application`.
pub struct App {
    state: handlers::state::ChatState,
    current_user: Option<User>,
    view: View,
    error: Option<String>,
    is_connected: bool,
    reconnect_attempts: u32,
    queued_messages: VecDeque<String>,
    client_seq: u64,
    seen_server_seqs: HashSet<u64>,
    online_usernames: Vec<String>,
    typing_users: HashMap<String, bool>,
    dm_rooms: HashMap<String, Uuid>,
    network_cmd_tx: Option<mpsc::Sender<network::client::ClientCommand>>,
    server_url: String,
}

impl App {
    fn network_cmd(&self, cmd: network::client::ClientCommand) {
        if let Some(ref tx) = self.network_cmd_tx {
            let _ = tx.try_send(cmd);
        }
    }

    fn view_login(&self) -> Element<'_, AppMessage> {
        login::view(&self.state.message_input, self.error.as_deref())
    }

    fn view_chat(&self) -> Element<'_, AppMessage> {
        let user = match &self.current_user {
            Some(u) => u,
            None => return text("Not logged in").into(),
        };

        let sidebar = sidebar::view(
            &self.state.rooms,
            self.state.active_room_id,
            user,
            &self.online_usernames,
            self.is_connected,
            self.reconnect_attempts,
            &self.typing_users,
        );

        let chat_area: Element<'_, AppMessage> =
            match self.state.active_room_id.and_then(|id| self.state.rooms.iter().find(|r| r.id == id)) {
                Some(room) => chat_window::view(
                    room,
                    &self.state.message_input,
                    user,
                    self.is_connected,
                    self.error.as_deref(),
                ),
                None => text("Select a room to start chatting")
                    .size(18)
                    .width(Length::Fill)
                    .height(Length::Fill)
                    .into(),
            };

        iced::widget::row![sidebar, chat_area].into()
    }
}

impl iced::Application for App {
    type Executor = iced::executor::Default;
    type Message = AppMessage;
    type Theme = iced::Theme;
    type Flags = ();

    fn new(_flags: ()) -> (Self, Command<AppMessage>) {
        let (_cmd_tx, _cmd_rx) = mpsc::channel(256);

        (
            Self {
                state: handlers::state::ChatState::new(),
                current_user: None,
                view: View::Login,
                error: None,
                is_connected: false,
                reconnect_attempts: 0,
                queued_messages: VecDeque::new(),
                client_seq: 0,
                seen_server_seqs: HashSet::new(),
                online_usernames: Vec::new(),
                typing_users: HashMap::new(),
                dm_rooms: HashMap::new(),
                network_cmd_tx: Some(_cmd_tx),
                server_url: "ws://127.0.0.1:9001".into(),
            },
            Command::none(),
        )
    }

    fn title(&self) -> String {
        match (&self.current_user, self.is_connected) {
            (Some(user), true) => format!("Chat App - {} (Online)", user.display_name),
            (Some(user), false) => format!("Chat App - {} (Reconnecting)", user.display_name),
            _ => "Chat App".into(),
        }
    }

    fn update(&mut self, message: Self::Message) -> Command<Self::Message> {
        match message {
            AppMessage::LoginUsernameChanged(username) => {
                self.state.message_input = username;
                self.error = None;
                Command::none()
            }
            AppMessage::Login => {
                let username = self.state.message_input.trim().to_string();
                if username.is_empty() {
                    self.error = Some("Username cannot be empty".into());
                    return Command::none();
                }
                if username.len() < 2 {
                    self.error = Some("Username must be at least 2 characters".into());
                    return Command::none();
                }
                let user = User::new(username.clone(), username.clone());
                let user_id = user.id;
                self.current_user = Some(user);
                self.state.current_user_id = Some(user_id);
                self.state.add_or_update_user(User::new(
                    username.clone(),
                    username.clone(),
                ));
                self.view = View::Chat;
                self.error = None;

                let server_url = self.server_url.clone();
                let uname = username.clone();
                let (cmd_tx, cmd_rx) = mpsc::channel(256);
                self.network_cmd_tx = Some(cmd_tx.clone());
                network::client::spawn_connection(server_url, uname, cmd_rx);

                Command::none()
            }
            AppMessage::SwitchToLogin => {
                self.network_cmd(network::client::ClientCommand::Disconnect);
                self.view = View::Login;
                self.current_user = None;
                self.state.current_user_id = None;
                self.is_connected = false;
                self.reconnect_attempts = 0;
                self.online_usernames.clear();
                self.typing_users.clear();
                self.dm_rooms.clear();
                Command::none()
            }

            AppMessage::SelectRoom(room_id) => {
                self.state.active_room_id = Some(room_id);
                if let Some(room) = self.state.rooms.iter_mut().find(|r| r.id == room_id) {
                    room.unread = 0;
                }
                Command::none()
            }
            AppMessage::CreateRoom(name) => {
                self.network_cmd(network::client::ClientCommand::CreateRoom { name });
                Command::none()
            }

            AppMessage::OpenDirectMessage { recipient } => {
                let room_id = self.state.rooms.iter()
                    .find(|r| r.room_type == RoomType::DirectMessage
                        && r.participants.iter().any(|p| p.username == recipient))
                    .map(|r| r.id);

                match room_id {
                    Some(id) => {
                        self.state.active_room_id = Some(id);
                    }
                    None => {
                        let other = User::new(recipient.clone(), recipient.clone());
                        let me = self.current_user.clone().unwrap_or_else(|| User::new("Unknown".into(), "Unknown".into()));
                        let room = Room::direct_message(me, other);
                        let local_id = room.id;
                        self.dm_rooms.insert(recipient, local_id);
                        self.state.rooms.push(room);
                        self.state.active_room_id = Some(local_id);
                    }
                }
                Command::none()
            }

            AppMessage::MessageInputChanged(input) => {
                self.state.message_input = input;
                if !self.state.message_input.is_empty() {
                    self.network_cmd(network::client::ClientCommand::Typing);
                }
                Command::none()
            }

            AppMessage::SendMessage => {
                let content = self.state.message_input.trim().to_string();
                if content.is_empty() {
                    return Command::none();
                }
                self.state.message_input.clear();

                if !self.is_connected {
                    self.queued_messages.push_back(content.clone());
                    self.error = Some("Offline: message queued for delivery".into());
                    return Command::none();
                }

                self.client_seq += 1;
                let seq = self.client_seq;
                let room_id = self.state.active_room_id;

                // Check if the active room is a direct message
                if let Some(rid) = room_id {
                    if let Some(room) = self.state.rooms.iter().find(|r| r.id == rid) {
                        if room.room_type == RoomType::DirectMessage {
                            if let Some(other) = room.participants.iter()
                                .find(|p| self.current_user.as_ref().map(|u| u.id) != Some(p.id))
                            {
                                self.network_cmd(network::client::ClientCommand::SendDirectMessage {
                                    recipient: other.username.clone(),
                                    content: content.clone(),
                                });
                                if let Some(ref user) = self.current_user {
                                    let msg = Message::text(user.id, user.username.clone(), content, seq);
                                    if let Some(r) = self.state.rooms.iter_mut().find(|r| r.id == rid) {
                                        r.messages.push(msg);
                                    }
                                }
                                return Command::none();
                            }
                        }
                    }
                }

                self.network_cmd(network::client::ClientCommand::SendMessage {
                    content: content.clone(),
                    room_id,
                });

                if let Some(ref user) = self.current_user {
                    if let Some(rid) = room_id {
                        let msg = Message::text(user.id, user.username.clone(), content, seq);
                        if let Some(room) = self.state.rooms.iter_mut().find(|r| r.id == rid) {
                            room.messages.push(msg);
                        }
                    }
                }
                Command::none()
            }

            AppMessage::TypingTick => Command::none(),

            AppMessage::NetworkEvent(event) => match event {
                NetworkEvent::Connected { user_id, users } => {
                    self.is_connected = true;
                    self.reconnect_attempts = 0;
                    self.state.current_user_id = Some(user_id);
                    self.online_usernames = users.clone();
                    self.error = None;

                    for username in &users {
                        if self.state.find_user_by_username(username).is_none() {
                            let u = User::new(username.clone(), username.clone());
                            self.state.add_or_update_user(u);
                        }
                    }

                    let queued: Vec<String> = self.queued_messages.drain(..).collect();
                    for content in queued {
                        self.client_seq += 1;
                        self.network_cmd(network::client::ClientCommand::SendMessage {
                            content,
                            room_id: None,
                        });
                    }

                    Command::none()
                }
                NetworkEvent::Disconnected { reason } => {
                    self.is_connected = false;
                    self.error = Some(format!("Disconnected: {}", reason));
                    self.reconnect_attempts += 1;
                    Command::none()
                }
                NetworkEvent::Reconnecting { attempt } => {
                    self.reconnect_attempts = attempt;
                    self.is_connected = false;
                    self.error = Some(format!("Reconnecting (attempt {})", attempt.min(6)));
                    Command::none()
                }
                NetworkEvent::Reconnected => {
                    self.is_connected = true;
                    self.reconnect_attempts = 0;
                    self.error = None;
                    Command::none()
                }
                NetworkEvent::MessageReceived { id: _, sender, content, server_seq, room_id } => {
                    if !self.seen_server_seqs.insert(server_seq) {
                        return Command::none();
                    }
                    if self.current_user.as_ref().map(|u| u.username.as_str()) == Some(sender.as_str()) {
                        return Command::none();
                    }

                    let target_room = room_id.or_else(|| {
                        self.state.active_room_id
                            .or_else(|| self.state.rooms.first().map(|r| r.id))
                    });

                    let sender_id = self.state.find_user_by_username(&sender)
                        .map(|u| u.id)
                        .unwrap_or(Uuid::nil());

                    let mut msg = Message::text(sender_id, sender.clone(), content, 0);
                    msg.server_seq = server_seq;

                    if let Some(rid) = target_room {
                        if let Some(room) = self.state.rooms.iter_mut().find(|r| r.id == rid) {
                            room.messages.push(msg);
                            if room.messages.len() > 500 {
                                room.messages.remove(0);
                            }
                        }
                    }
                    Command::none()
                }
                NetworkEvent::UserJoined { username } => {
                    if !self.online_usernames.contains(&username) {
                        self.online_usernames.push(username.clone());
                    }
                    let content = format!("{} joined the chat", username);
                    self.client_seq += 1;
                    let msg = Message::join_leave(
                        "System".into(), content, MessageType::Join, self.client_seq,
                    );
                    if let Some(room_id) = self.state.active_room_id {
                        if let Some(room) = self.state.rooms.iter_mut().find(|r| r.id == room_id) {
                            room.messages.push(msg);
                        }
                    }
                    Command::none()
                }
                NetworkEvent::UserLeft { username } => {
                    self.online_usernames.retain(|u| u != &username);
                    let content = format!("{} left the chat", username);
                    self.client_seq += 1;
                    let msg = Message::join_leave(
                        "System".into(), content, MessageType::Leave, self.client_seq,
                    );
                    if let Some(room_id) = self.state.active_room_id {
                        if let Some(room) = self.state.rooms.iter_mut().find(|r| r.id == room_id) {
                            room.messages.push(msg);
                        }
                    }
                    Command::none()
                }
                NetworkEvent::UserTyping { username } => {
                    self.typing_users.insert(username, true);
                    Command::none()
                }
                NetworkEvent::ServerError { code, message } => {
                    self.error = Some(format!("Server error [{}]: {}", code, message));
                    if code == "duplicate_username" {
                        if let Some(ref user) = self.current_user {
                            self.error = Some(format!(
                                "Username '{}' is already taken. Please try another.",
                                user.display_name
                            ));
                        }
                    }
                    Command::none()
                }
                NetworkEvent::HistoryReplayed { count } => {
                    if count > 0 {
                        self.error = Some(format!("Replayed {} history messages", count));
                    }
                    Command::none()
                }
                NetworkEvent::MessageEdited { id, new_content, edited_at, room_id: _ } => {
                    for room in &mut self.state.rooms {
                        if let Some(msg) = room.messages.iter_mut().find(|m| m.id == id) {
                            msg.content = new_content;
                            msg.edited = true;
                            msg.edited_at = Some(edited_at);
                            break;
                        }
                    }
                    Command::none()
                }
                NetworkEvent::MessageDeleted { id, room_id: _ } => {
                    for room in &mut self.state.rooms {
                        if let Some(msg) = room.messages.iter_mut().find(|m| m.id == id) {
                            msg.deleted = true;
                            break;
                        }
                    }
                    Command::none()
                }
                NetworkEvent::DirectMessageReceived { id: _, sender, content, server_seq, conversation_id } => {
                    if !self.seen_server_seqs.insert(server_seq) {
                        return Command::none();
                    }

                    let is_me = self.current_user.as_ref().map(|u| u.username.as_str()) == Some(sender.as_str());

                    // Reconcile local room ID with server conversation_id
                    if !self.state.rooms.iter().any(|r| r.id == conversation_id) {
                        let other_name = if is_me {
                            self.dm_rooms.iter()
                                .find(|(_, id)| self.state.rooms.iter().any(|r| r.id == **id))
                                .map(|(name, _)| name.clone())
                                .unwrap_or_else(|| {
                                    let stale: Vec<String> = self.dm_rooms.keys().cloned().collect();
                                    for name in &stale { self.dm_rooms.remove(name); }
                                    "Unknown".to_string()
                                })
                        } else {
                            sender.clone()
                        };

                        if let Some(local_id) = self.dm_rooms.get(&other_name).copied() {
                            if let Some(room) = self.state.rooms.iter_mut().find(|r| r.id == local_id) {
                                room.id = conversation_id;
                                self.dm_rooms.insert(other_name, conversation_id);
                            }
                        } else {
                            let other = User::new(other_name.clone(), other_name);
                            let me = self.current_user.clone().unwrap_or_else(|| User::new("Unknown".into(), "Unknown".into()));
                            let mut room = Room::direct_message(me, other);
                            room.id = conversation_id;
                            self.state.rooms.push(room);
                            self.state.active_room_id = Some(conversation_id);
                        }
                    }

                    if is_me { return Command::none(); }

                    let sender_id = self.state.find_user_by_username(&sender)
                        .map(|u| u.id)
                        .unwrap_or(Uuid::nil());
                    let mut msg = Message::text(sender_id, sender, content, 0);
                    msg.server_seq = server_seq;
                    if let Some(room) = self.state.rooms.iter_mut().find(|r| r.id == conversation_id) {
                        room.messages.push(msg);
                        if room.messages.len() > 500 {
                            room.messages.remove(0);
                        }
                    }
                    Command::none()
                }
                NetworkEvent::RoomCreated { room_id, name, created_by } => {
                    let owner = self.state.find_user_by_username(&created_by)
                        .cloned()
                        .or_else(|| {
                            let u = User::new(created_by.clone(), created_by.clone());
                            self.state.add_or_update_user(u.clone());
                            Some(u)
                        });

                    let mut room = Room::channel(name.clone(), owner.unwrap_or_else(|| User::new("System".into(), "System".into())));
                    room.id = room_id;
                    if !self.state.rooms.iter().any(|r| r.id == room_id) {
                        self.state.rooms.push(room);
                    }
                    self.state.active_room_id = Some(room_id);
                    Command::none()
                }
                NetworkEvent::RoomList { rooms } => {
                    for info in &rooms {
                        if !self.state.rooms.iter().any(|r| r.id == info.room_id) {
                            let room = Room::channel(info.name.clone(), User::new("System".into(), "System".into()));
                            let mut r = room;
                            r.id = info.room_id;
                            self.state.rooms.push(r);
                        }
                    }
                    if self.state.active_room_id.is_none() {
                        self.state.active_room_id = self.state.rooms.first().map(|r| r.id);
                    }
                    Command::none()
                }
                NetworkEvent::RoomJoined { room_id, participants } => {
                    for username in &participants {
                        if self.state.find_user_by_username(username).is_none() {
                            let u = User::new(username.clone(), username.clone());
                            self.state.add_or_update_user(u);
                        }
                    }
                    if !self.state.rooms.iter().any(|r| r.id == room_id) {
                        if let Some(first) = participants.first() {
                            let owner = self.state.find_user_by_username(first)
                                .cloned()
                                .unwrap_or_else(|| User::new(first.clone(), first.clone()));
                            let room = Room::channel(String::from("Room"), owner);
                            let mut r = room;
                            r.id = room_id;
                            self.state.rooms.push(r);
                        }
                    }
                    self.state.active_room_id = Some(room_id);
                    Command::none()
                }
                NetworkEvent::UserJoinedRoom { room_id: _, username: _ } => {
                    Command::none()
                }
                NetworkEvent::UserLeftRoom { room_id: _, username: _ } => {
                    Command::none()
                }
            },

            AppMessage::Connected { user_id, users } => {
                self.is_connected = true;
                self.state.current_user_id = Some(user_id);
                self.online_usernames = users;
                Command::none()
            }
            AppMessage::Disconnected(reason) => {
                self.is_connected = false;
                self.error = Some(format!("Disconnected: {}", reason));
                Command::none()
            }
            AppMessage::Reconnecting(attempt) => {
                self.reconnect_attempts = attempt;
                Command::none()
            }
            AppMessage::Reconnected => {
                self.is_connected = true;
                self.error = None;
                Command::none()
            }
            AppMessage::MessageReceived { id: _, sender, content, server_seq, room_id } => {
                if !self.seen_server_seqs.insert(server_seq) {
                    return Command::none();
                }
                if self.current_user.as_ref().map(|u| u.username.as_str()) == Some(sender.as_str()) {
                    return Command::none();
                }
                let target_room = room_id.or(self.state.active_room_id).unwrap_or_default();
                let sender_id = self.state.find_user_by_username(&sender)
                    .map(|u| u.id)
                    .unwrap_or(Uuid::nil());
                let mut msg = Message::text(sender_id, sender, content, 0);
                msg.server_seq = server_seq;
                if let Some(room) = self.state.rooms.iter_mut().find(|r| r.id == target_room) {
                    room.messages.push(msg);
                }
                Command::none()
            }
            AppMessage::UserJoined(username) => {
                if !self.online_usernames.contains(&username) {
                    self.online_usernames.push(username);
                }
                Command::none()
            }
            AppMessage::UserLeft(username) => {
                self.online_usernames.retain(|u| u != &username);
                Command::none()
            }
            AppMessage::UserTyping(username) => {
                self.typing_users.insert(username, true);
                Command::none()
            }
            AppMessage::ServerError(code, message) => {
                self.error = Some(format!("Server error [{}]: {}", code, message));
                Command::none()
            }
            AppMessage::HistoryReplayed(count) => {
                if count > 0 {
                    self.error = Some(format!("Replayed {} messages", count));
                }
                Command::none()
            }
            AppMessage::RoomCreated { room_id, name, created_by } => {
                let owner = User::new(created_by.clone(), created_by);
                let mut room = Room::channel(name, owner);
                room.id = room_id;
                if !self.state.rooms.iter().any(|r| r.id == room_id) {
                    self.state.rooms.push(room);
                }
                Command::none()
            }
            AppMessage::RoomList { rooms } => {
                for info in &rooms {
                    if !self.state.rooms.iter().any(|r| r.id == info.room_id) {
                        let room = Room::channel(info.name.clone(), User::new("System".into(), "System".into()));
                        let mut r = room;
                        r.id = info.room_id;
                        self.state.rooms.push(r);
                    }
                }
                Command::none()
            }
            AppMessage::RoomJoined { room_id, participants: _ } => {
                self.state.active_room_id = Some(room_id);
                Command::none()
            }
            AppMessage::UserJoinedRoom { room_id: _, username: _ } => Command::none(),
            AppMessage::UserLeftRoom { room_id: _, username: _ } => Command::none(),
            AppMessage::FlushQueue => {
                let queued: Vec<String> = self.queued_messages.drain(..).collect();
                for content in queued {
                    if self.is_connected {
                        self.client_seq += 1;
                        self.network_cmd(network::client::ClientCommand::SendMessage {
                            content,
                            room_id: None,
                        });
                    } else {
                        self.queued_messages.push_back(content);
                    }
                }
                Command::none()
            }

            AppMessage::MessageEdited { id, new_content, edited_at, room_id: _ } => {
                for room in &mut self.state.rooms {
                    if let Some(msg) = room.messages.iter_mut().find(|m| m.id == id) {
                        msg.content = new_content;
                        msg.edited = true;
                        msg.edited_at = Some(edited_at);
                        break;
                    }
                }
                Command::none()
            }
            AppMessage::MessageDeleted { id, room_id: _ } => {
                for room in &mut self.state.rooms {
                    if let Some(msg) = room.messages.iter_mut().find(|m| m.id == id) {
                        msg.deleted = true;
                        break;
                    }
                }
                Command::none()
            }
            AppMessage::Tick => Command::none(),
        }
    }

    fn view(&self) -> Element<'_, Self::Message> {
        match self.view {
            View::Login => self.view_login(),
            View::Chat => self.view_chat(),
        }
    }

    fn subscription(&self) -> Subscription<Self::Message> {
        use tokio_stream::StreamExt;

        iced::subscription::unfold(
            std::any::TypeId::of::<App>(),
            None::<tokio_stream::wrappers::ReceiverStream<NetworkEvent>>,
            |state| async {
                let mut stream = match state {
                    Some(s) => s,
                    None => {
                        let (tx, rx) = mpsc::channel(256);
                        network::client::set_event_sender(tx);
                        tokio_stream::wrappers::ReceiverStream::new(rx)
                    }
                };

                if let Some(event) = stream.next().await {
                    (AppMessage::NetworkEvent(event), Some(stream))
                } else {
                    tokio::time::sleep(std::time::Duration::from_millis(50)).await;
                    (AppMessage::Tick, Some(stream))
                }
            },
        )
    }
}
