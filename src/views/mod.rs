//! Stateless Iced UI view functions.
//!
//! Each module provides a `pub fn view(...)` that returns
//! `Element<'_, AppMessage>`. Views are pure — they take data
//! by reference and produce UI elements without side effects.

pub mod chat_window;
pub mod login;
pub mod sidebar;
