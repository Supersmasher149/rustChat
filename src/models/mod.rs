//! Domain data types shared across the application.
//!
//! Provides `User`, `Room`, and `Message` types with their associated enums.
//! All types implement `Serialize`/`Deserialize` for JSON transport.

pub mod message;
pub mod room;
pub mod user;

pub use message::Message;
pub use message::MessageType;
pub use room::Room;
pub use room::RoomType;
pub use user::User;
pub use user::UserStatus;
