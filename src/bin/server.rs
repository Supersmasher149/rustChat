//! Binary entrypoint for the chat server.
//!
//! Accepts an optional address argument (default: `0.0.0.0:9001`).
//! Run with:
//!
//! ```bash
//! cargo run --bin server
//! cargo run --bin server -- 127.0.0.1:9001
//! RUST_LOG=info cargo run --bin server
//! ```

use std::env;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    env_logger::init();

    let addr = env::args().nth(1).unwrap_or_else(|| "0.0.0.0:9001".into());

    log::info!("Starting chat server on {}", addr);

    chat_app::network::server::start_server(&addr).await
}
