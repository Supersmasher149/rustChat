//! Binary entrypoint for the chat application.
//!
//! Initializes the logger and launches the Iced GUI application.
//! Connects to `ws://127.0.0.1:9001` by default.

use iced::Application;

fn main() -> iced::Result {
    env_logger::init();
    <chat_app::App as Application>::run(iced::Settings::default())
}
