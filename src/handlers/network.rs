//! Network bridge — **unused.** This module wraps the WebSocket client but is
//! not referenced by any other code. The actual network integration is
//! inlined in `lib.rs` via `EVENT_TX` and direct `mpsc` channels.

use tokio::sync::mpsc;

use crate::network::client::{spawn_connection, ClientCommand, NetworkEvent};

pub struct NetworkBridge {
    cmd_tx: mpsc::Sender<ClientCommand>,
    pub connected: bool,
    pub username: String,
    pub server_url: String,
}

impl NetworkBridge {
    pub fn new(server_url: String) -> Self {
        let (cmd_tx, _) = mpsc::channel(256);
        Self {
            cmd_tx,
            connected: false,
            username: String::new(),
            server_url,
        }
    }

    pub fn connect(&mut self, username: String) {
        let url = self.server_url.clone();
        let uname = username.clone();
        let (cmd_tx, cmd_rx) = mpsc::channel(256);
        self.cmd_tx = cmd_tx;
        self.username = username;
        spawn_connection(url, uname, cmd_rx);
    }

    pub fn send_message(&self, content: String) {
        let cmd = ClientCommand::SendMessage { content, room_id: None };
        let _ = self.cmd_tx.try_send(cmd);
    }

    pub fn send_typing(&self) {
        let _ = self.cmd_tx.try_send(ClientCommand::Typing);
    }

    pub fn disconnect(&self) {
        let _ = self.cmd_tx.try_send(ClientCommand::Disconnect);
    }

    pub fn subscribe(&self) -> mpsc::Receiver<NetworkEvent> {
        let (tx, rx) = mpsc::channel(256);
        crate::network::client::set_event_sender(tx);
        rx
    }
}
