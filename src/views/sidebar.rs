//! Sidebar view — room list, online users, connection status, and logout button.

use std::collections::HashMap;

use iced::{
    widget::{button, column, container, row, text, Space},
    Alignment, Color, Element, Length,
};
use uuid::Uuid;

use crate::models::{Room, RoomType, User};
use crate::AppMessage;

/// Renders the chat sidebar with connection status, room list, online users, and logout.
pub fn view<'a>(
    rooms: &'a [Room],
    active_room_id: Option<Uuid>,
    current_user: &'a User,
    online_users: &'a [String],
    is_connected: bool,
    reconnect_attempts: u32,
    typing_users: &HashMap<String, bool>,
) -> Element<'a, AppMessage> {
    let mut items: Vec<Element<'a, AppMessage>> = Vec::new();

    let status_color = if is_connected {
        Color::from_rgb(0.0, 0.8, 0.2)
    } else {
        Color::from_rgb(0.8, 0.2, 0.0)
    };
    let status_text: String = if is_connected {
        "Connected".into()
    } else if reconnect_attempts > 0 {
        format!("Reconnecting (attempt {})", reconnect_attempts.min(6))
    } else {
        "Disconnected".into()
    };
    items.push(
        row![
            text("●")
                .style(status_color)
                .size(12),
            text(status_text).size(12).style(Color::from_rgb(0.6, 0.6, 0.6)),
        ]
        .spacing(4)
        .into(),
    );
    items.push(Space::with_height(8).into());

    items.push(text("Channels").size(16).into());
    items.push(Space::with_height(4).into());

    for room in rooms {
        if room.room_type == RoomType::DirectMessage {
            continue;
        }
        let is_active = active_room_id == Some(room.id);
        let prefix = if is_active { "▸" } else { " " };
        let unread_str = if room.unread > 0 {
            format!(" ({})", room.unread)
        } else {
            String::new()
        };
        let label = format!("{} #{}{}", prefix, room.name, unread_str);

        let btn = button(text(label).size(13))
            .on_press(AppMessage::SelectRoom(room.id))
            .width(Length::Fill)
            .style(if is_active {
                iced::theme::Button::Primary
            } else {
                iced::theme::Button::Secondary
            });

        items.push(btn.into());
    }

    let dm_rooms: Vec<&Room> = rooms.iter().filter(|r| r.room_type == RoomType::DirectMessage).collect();
    if !dm_rooms.is_empty() {
        items.push(Space::with_height(8).into());
        items.push(text("Direct Messages").size(16).into());
        items.push(Space::with_height(4).into());

        for room in dm_rooms {
            let is_active = active_room_id == Some(room.id);
            let prefix = if is_active { "▸" } else { " " };
            let unread_str = if room.unread > 0 {
                format!(" ({})", room.unread)
            } else {
                String::new()
            };
            let other = room.participants.iter()
                .find(|p| p.id != current_user.id)
                .map(|p| p.username.as_str())
                .unwrap_or("Unknown");
            let label = format!("{} @{}{}", prefix, other, unread_str);

            let btn = button(text(label).size(13))
                .on_press(AppMessage::SelectRoom(room.id))
                .width(Length::Fill)
                .style(if is_active {
                    iced::theme::Button::Primary
                } else {
                    iced::theme::Button::Secondary
                });

            items.push(btn.into());
        }
    }

    items.push(Space::with_height(16).into());

    items.push(text("Online").size(16).into());
    items.push(Space::with_height(4).into());

    for username in online_users {
        if username == &current_user.username {
            continue;
        }
        let is_typing = typing_users.get(username).copied().unwrap_or(false);
        let typing_indicator = if is_typing { " ✎" } else { "" };
        let label = format!("  {}{}", username, typing_indicator);

        let user_row = row![
            text(label)
                .size(13)
                .style(if is_typing {
                    Color::from_rgb(0.4, 0.6, 0.9)
                } else {
                    Color::from_rgb(0.8, 0.8, 0.8)
                }),
            button(text("DM").size(11))
                .on_press(AppMessage::OpenDirectMessage { recipient: username.clone() })
                .style(iced::theme::Button::Secondary)
                .padding(2),
        ]
        .spacing(8)
        .align_items(Alignment::Center);

        items.push(user_row.into());
    }

    items.push(Space::with_height(Length::Fill).into());

    let user_label = text(format!(
        "{} ({:?})",
        current_user.display_name,
        if is_connected { "Online" } else { "Offline" }
    ))
    .size(12);

    items.push(user_label.into());
    items.push(
        button(text("Logout").size(12))
            .on_press(AppMessage::SwitchToLogin)
            .width(Length::Fill)
            .style(iced::theme::Button::Destructive)
            .into(),
    );

    let sidebar = column(items).spacing(5).padding(12).width(220);

    container(sidebar)
        .width(220)
        .height(Length::Fill)
        .style(|theme: &iced::Theme| {
            let palette = theme.extended_palette();
            container::Appearance {
                background: Some(palette.background.weak.color.into()),
                ..Default::default()
            }
        })
        .into()
}
