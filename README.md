# Chat App

A real-time chat application built with Rust, featuring a native GUI client and a WebSocket server.

## Features

- **Login screen** with username validation (minimum 2 characters)
- **Server-managed rooms** with create, join, and leave support (default "General" room)
- **Online user list** with typing indicators
- **Real-time messaging** via WebSocket protocol
- **Offline message queuing** — messages sent while disconnected are delivered on reconnection
- **Automatic reconnection** with exponential backoff (0s, 1s, 2s, 4s, 8s, 16s, 30s cap)
- **Message deduplication** via server-assigned sequence numbers
- **Connection status indicator** with reconnection attempt display
- **History replay** — past messages are stored server-side and replayed on connection
- **Graceful disconnect** — sends `Leave` message before closing
- **Server heartbeat** — 15-second check; clients inactive for 60s are removed

## Architecture Overview

```
┌──────────────┐     WebSocket      ┌──────────────────┐
│  GUI Client  │ ◄─────────────────►│  Chat Server     │
│  (Iced 0.12) │     JSON over WS   │  (tokio-based)   │
└──────────────┘                    └──────────────────┘
```

The application is a single Rust crate (`chat_app`) with two binaries:
- **`chat_app`** (`src/main.rs`) — launches the Iced GUI and connects to the server
- **`server`** (`src/bin/server.rs`) — starts the WebSocket chat server

Communication uses JSON-serialized tagged enums over WebSocket.

## Technology Stack

| Component | Technology |
|-----------|-----------|
| GUI Framework | Iced 0.12 |
| Async Runtime | Tokio (full features) |
| WebSocket Client | tokio-tungstenite 0.21 |
| WebSocket Server | tokio-tungstenite 0.21 / tungstenite 0.21 |
| Serialization | serde / serde_json |
| UUID Generation | uuid (v4 + serde) |
| Timestamps | chrono (serde feature) |
| Logging | log + env_logger |
| Stream Utilities | tokio-stream 0.1 |
| Futures | futures 0.3 |

## Installation

### Prerequisites

- Rust toolchain (edition 2024). Install via [rustup](https://rustup.rs/).
- Visual Studio Build Tools or MSVC (Windows) / GCC or Clang (Linux/macOS) for native compilation.

### Clone

```bash
git clone <repository-url>
cd chat_app
```

## Building

```bash
cargo build    # debug build
cargo build --release   # release build
```

## Running

### Start the server

```bash
cargo run --bin server                          # default: 0.0.0.0:9001
cargo run --bin server -- 127.0.0.1:9001        # custom address
RUST_LOG=info cargo run --bin server            # with logging
```

The server starts a WebSocket chat server on the given address and runs until terminated (Ctrl+C).

### Start the client

```bash
cargo run
```

The client launches the GUI and connects to `ws://127.0.0.1:9001`.

## Configuration

Configuration is currently hardcoded:

| Setting | Default | Location |
|---------|---------|----------|
| Server URL | `ws://127.0.0.1:9001` | `src/lib.rs:134` |
| Reconnect backoff | 0,1,2,4,8,16,30s cap | `src/network/client.rs:92-103` |
| Server heartbeat interval | 15s | `src/network/server.rs:44` |
| Client stale timeout | 60s | `src/network/server.rs:51` |
| Client keepalive interval | 25s | `src/network/client.rs:195` |
| Max messages per room | 500 | `src/lib.rs:326` |
| Join response timeout | 10s | `src/network/client.rs:129` |

## Environment Variables

This project uses **no environment variables**. The `env_logger` crate respects `RUST_LOG` for log level filtering:

```bash
RUST_LOG=info cargo run
RUST_LOG=debug cargo run
```

## Screenshots

*No screenshots available. The application renders a login view and a chat view with sidebar.*

## Troubleshooting

See [docs/troubleshooting.md](docs/troubleshooting.md).

## FAQ

**Q: Can I run multiple clients?**
A: Yes. The server tracks each connection independently. Duplicate usernames are rejected.

**Q: Where are messages stored?**
A: Messages are stored in the server's memory via the `Storage` trait (`InMemoryStorage` by default). A SQLite backend is planned for durable persistence. Server restart loses all data.

**Q: How do I stop the client gracefully?**
A: Click the Logout button, which sends a `Leave` message over WebSocket.

**Q: How do I stop the server?**
A: The server runs until the process is terminated (Ctrl+C).

## Development Workflow

See [docs/development.md](docs/development.md).

## Directory Structure

```
chat_app/
├── Cargo.toml          # Crate manifest and dependencies
├── Cargo.lock          # Locked dependency versions
├── AGENTS.md           # Agent instructions (maintainer)
├── .gitignore          # Ignores /target
├── src/
│   ├── main.rs         # Client binary entrypoint
│   ├── lib.rs          # App state, Application trait impl, message routing
│   ├── bin/
│   │   └── server.rs   # Server binary entrypoint
│   ├── models/         # Data types (User, Room, Message)
│   ├── network/        # WebSocket client, server, protocol definitions
│   ├── handlers/       # State management and network bridge
│   ├── views/          # Iced UI views (login, sidebar, chat window)
│   └── utils/          # Utility functions
└── docs/               # Documentation (this directory)
```

## Roadmap

See [ROADMAP.md](ROADMAP.md) for the full, prioritized feature plan.

## License

**UNKNOWN** — No license file is present in this repository.
