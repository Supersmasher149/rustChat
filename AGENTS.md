# chat_app — AGENTS.md

## Build & run

```powershell
cargo build                      # debug build
cargo run                        # launches the GUI client (connects to ws://127.0.0.1:9001)
cargo test                       # no tests exist yet — compiles cleanly
```

No formatter, linter, or CI config present. No workspace — single crate.

## What's new (room management)

- Server has a room registry (`ServerRoom` struct with ID, name, creator, participants)
- Default "General" room (id = `Uuid::nil()`) created on startup
- All new clients auto-join the General room
- Clients create rooms via `ClientMessage::CreateRoom` — server broadcasts `RoomCreated`
- Messages are scoped to rooms via `room_id: Option<Uuid>` (backward compat: `None` routes to General)
- History is room-scoped via `Storage::get_room_history()`
- Client receives `RoomList` on connect (replaces local-only room creation)

## Architecture

- **Entrypoint**: `src/main.rs` calls `<App as iced::Application>::run(iced::Settings::default())`.
- **App**: `src/lib.rs` — `App` struct implements `iced::Application` trait.
- **Views**: `src/views/` — stateless pure functions returning `Element<'_, AppMessage>`.
- **Network layer**: `src/network/client.rs` — WebSocket client running on a `tokio::spawn` task. Communicates with the UI thread via `mpsc` channels. Event sender is stored in a static `OnceLock`.
- **Server**: `src/network/server.rs` — `pub async fn start_server(addr)`. No binary entrypoint; must be called from a separate `[[bin]]` or a feature-gated main.
- **Protocol**: `src/network/protocol.rs` — JSON over WebSocket with `#[serde(tag = "type")]` tagged enums.

## Iced 0.12 quirks (agents get these wrong)

- Use `iced::Application` **trait**, not `iced::application()` (that's a module, not a function).
- Button styles: use `iced::theme::Button::Primary` / `::Secondary` / `::Destructive` — `button::primary` and `button::secondary` do **not** exist.
- Column/Row alignment: `align_items(Alignment::Center)` — `align_x()` / `align_y()` do **not** exist.
- `Container` borders/backgrounds: use closures `\|theme: &iced::Theme\| { container::Appearance { ... } }`.
- `Button` custom styles: `button(...).style(iced::theme::Button::Custom(Box::new(\|theme\| ...)))`.

## Rust edition 2024 quirks

- Do **not** use `ref` in `if let` or `match` patterns matching on references — the edition implicitly borrows. Write `if let (Some(user), ..) = (&self.field, ..)` not `if let (Some(ref user), ..) = ...`.

## Network reliability features

| Mechanism | Location |
|-----------|----------|
| Reconnect exponential backoff | `backoff_duration()` in `client.rs` — 0,1,2,4,8,16,30s |
| Server heartbeat | 15s checker; 60s timeout → stale client removal |
| Client keepalive | 25s interval sends `Pong` messages |
| Offline message queue | `VecDeque<String>` in App state, drained on reconnect |
| Deduplication | `seen_server_seqs: HashSet<u64>` prevents duplicate `server_seq` values |
| History replay | Server sends `History` on reconnect; client emits `HistoryReplayed` |
| Graceful disconnect | Sends `ClientMessage::Leave` before closing |

## Dependencies to know

- `uuid` needs both `"v4"` and `"serde"` features for `#[derive(Serialize)]`.
- `chrono` needs `"serde"` feature for serde support.
- `tokio-tungstenite` version must match `tungstenite` version (both pinned at `0.21`).

## Message editing & deletion

- **Protocol**: `ClientMessage::EditMessage { id, new_content }` and `DeleteMessage { id }`.
- **Server**: Broadcasts `ServerMessage::MessageEdited { id, new_content, edited_at }` / `MessageDeleted { id }` to all clients.
- **Client**: `NetworkEvent::MessageEdited` / `MessageDeleted` → `AppMessage` → updates local `Message` (sets `edited`/`deleted` flags).
- **UI**: Already renders `(edited)` suffix and `[message deleted]` placeholder.
- Edits/deletions are broadcast-only (not persisted to storage in this pass).

## Private / direct messages

- **Protocol**: `ClientMessage::DirectMessage { recipient, content, client_seq }` and `ServerMessage::DirectMessage { id, sender, content, timestamp, server_seq, conversation_id }`.
- **Server**: Looks up recipient by username, generates a deterministic `conversation_id` (from sorted user UUID pair via `DmConversations` map), broadcasts the DM to all clients (clients filter by `conversation_id`).
- **Client**: `ClientCommand::SendDirectMessage { recipient, content }` → `ClientMessage::DirectMessage`. `NetworkEvent::DirectMessageReceived` → local room creation/message routing.
- **UI**: Sidebar has "DM" button next to each online user. DM conversations appear in a "Direct Messages" section with `@username` prefix. `RoomType::DirectMessage` distinguishes DM rooms from channels.
- **Flow**: Click "DM" → pre-creates a local room (tracked in `dm_rooms: HashMap<String, Uuid>`) → first message sent triggers server conversation creation → server broadcasts back → local room ID is reconciled with server's `conversation_id`.
- Privacy is wire-visible (broadcast to all clients) but UI-scoped (only participants see the messages). True private delivery would require per-client channels.

## What's missing

- No tests exist anywhere (no `tests/` dir, no `#[cfg(test)]` modules).
- Server has no binary entrypoint — needs a `[[bin]]` section or feature-gated `main.rs`.
- No CI, no linter config, no formatter config.
- The `handlers/` module exists but `NetworkBridge` struct in `handlers/network.rs` is unused — the actual bridge is inlined in `lib.rs`.
