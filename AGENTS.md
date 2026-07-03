# chat_app — AGENTS.md

## Build & run

```bash
cargo build                      # debug
cargo run                        # GUI client (connects to ws://127.0.0.1:9001)
cargo run --bin server           # start WebSocket server on 0.0.0.0:9001
cargo run --bin server -- 127.0.0.1:9001  # custom address
RUST_LOG=info cargo run          # enable logging
cargo test                       # compiles cleanly; no tests exist
```

Single crate, two binaries (`chat_app` + `server`). No formatter, linter, CI, or workspace.

## Architecture

| Layer | Location | Role |
|-------|----------|------|
| Entrypoint | `src/main.rs` | `<App as Application>::run(...)` via `iced::Application` trait |
| App state & routing | `src/lib.rs` | `App` struct, `AppMessage` enum, `iced::Application` impl |
| Views | `src/views/` | Stateless pure functions returning `Element<'_, AppMessage>` |
| Network client | `src/network/client.rs` | `tokio::spawn` task; global `OnceLock<mpsc::Sender<NetworkEvent>>` for UI thread comms |
| Server | `src/network/server.rs` | `pub async fn start_server(addr)` called from `src/bin/server.rs` |
| Protocol | `src/network/protocol.rs` | `#[serde(tag = "type")]` JSON enums over WebSocket |
| Models | `src/models/` | `User`, `Room`, `Message` + `RoomType` / `MessageType` enums |
| State container | `src/handlers/state.rs` | `ChatState` — owned by `App` |
| Dead code | `src/handlers/network.rs` | `NetworkBridge` struct — **unused**; bridge is inlined in `lib.rs` |

## Iced 0.12 API (agents get these wrong)

- Use `iced::Application` **trait**, not `iced::application()` module.
- Button styles: `iced::theme::Button::Primary` / `::Secondary` / `::Destructive` — `button::primary` etc. do **not** exist.
- Column/Row alignment: `align_items(Alignment::Center)` — no `align_x()`/`align_y()`.
- `Container` borders/backgrounds: use `|theme: &iced::Theme| container::Appearance { ... }` closures.
- `Button` custom styles: `.style(iced::theme::Button::Custom(Box::new(|theme| ...)))`.

## Rust edition 2024

No `ref` in `if let`/`match` on references — edition implicitly borrows. Write `if let (Some(user), ..) = (&self.field, ..)`.

## Network flow

- Client sends `ClientMessage::Join { username }` on connect; receives `Joined { user_id, users }`.
- Messages routed to rooms via `room_id: Option<Uuid>` — `None` → General room.
- Client deduplicates via `seen_server_seqs: HashSet<u64>`.
- Offline messages queued in `VecDeque<String>` on `App`, drained on reconnect.
- Reconnect backoff: 0,1,2,4,8,16,30s cap (`backoff_duration()` in `client.rs`).
- Client sends `Pong` every 25s; server heartbeat checks every 15s, 60s timeout → stale removal.
- Edits/deletions broadcast-only (not persisted). Messages capped at 500/room client-side, 10k server-side.

## DM protocol

`ClientMessage::DirectMessage { recipient, content, client_seq }` → server sends `ServerMessage::DirectMessage` privately to **sender only** (for `conversation_id` reconciliation) and **recipient only** via per-client `mpsc::unbounded_channel` inboxes — no broadcast. Conversation IDs are deterministic from sorted user UUID pairs via `DmConversations` map.

## Hardcoded config (src/lib.rs)

| Setting | Default |
|---------|---------|
| Server URL | `ws://127.0.0.1:9001` |
| Max messages/room | 500 |
