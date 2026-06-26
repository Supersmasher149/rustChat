//! Chat window view — message history, input field, send button, and error banner.

use iced::{
    widget::{
        button, column, container, row, scrollable, text, text_input, Space,
    },
    Alignment, Color, Element, Length,
};

use crate::models::{MessageType, Room, User};
use crate::AppMessage;

/// Renders the main chat area for a room: header, error banner, scrollable message list,
/// text input, and send button.
///
/// System/Join/Leave messages are rendered as muted text.
/// The last 100 messages are displayed (`.rev().take(100).rev()`).
/// Deleted messages show `[message deleted]`.
pub fn view<'a>(
    room: &'a Room,
    message_input: &'a str,
    current_user: &'a User,
    is_connected: bool,
    error: Option<&'a str>,
) -> Element<'a, AppMessage> {
    let header = text(&room.name).size(22);

    let error_banner: Option<Element<'a, AppMessage>> =
        error.map(|msg| {
            container(
                text(msg)
                    .style(Color::from_rgb(1.0, 0.4, 0.3))
                    .size(13),
            )
            .padding(8)
            .width(Length::Fill)
            .style(|theme: &iced::Theme| {
                let palette = theme.extended_palette();
                container::Appearance {
                    background: Some(palette.danger.weak.color.into()),
                    ..Default::default()
                }
            })
            .into()
        });

    let mut message_elements: Vec<Element<'a, AppMessage>> = Vec::new();

    for msg in room.messages.iter().rev().take(100).rev() {
        if msg.deleted {
            message_elements.push(
                text("[message deleted]")
                    .style(Color::from_rgb(0.5, 0.5, 0.5))
                    .size(12)
                    .into(),
            );
            continue;
        }

        let is_own = msg.sender_id == current_user.id;
        let el: Element<'a, AppMessage> = match msg.message_type {
            MessageType::System | MessageType::Join | MessageType::Leave => {
                text(&msg.content)
                    .style(Color::from_rgb(0.5, 0.5, 0.5))
                    .size(12)
                    .into()
            }
            MessageType::Text => {
                let timestamp = msg.timestamp.format("%H:%M").to_string();
                let sender_display = if is_own {
                    "You".to_string()
                } else {
                    msg.sender_username.clone()
                };
                let edit_indicator = if msg.edited { " (edited)" } else { "" };

                let content_text = format!("{}: {}{}", sender_display, msg.content, edit_indicator);

                let mut msg_row = row![
                    text(timestamp)
                        .style(Color::from_rgb(0.5, 0.5, 0.5))
                        .size(11),
                    text(content_text)
                        .size(14)
                        .style(if is_own {
                            Color::from_rgb(0.8, 0.8, 1.0)
                        } else {
                            Color::from_rgb(0.9, 0.9, 0.9)
                        }),
                ]
                .spacing(8);

                if !msg.reactions.is_empty() {
                    let mut reaction_row = row![].spacing(4);
                    for (emoji, users) in &msg.reactions {
                        reaction_row = reaction_row.push(
                            text(format!("{} {}", emoji, users.len()))
                                .size(12)
                                .style(Color::from_rgb(0.6, 0.6, 0.6)),
                        );
                    }
                    msg_row = msg_row.push(reaction_row);
                }

                msg_row.into()
            }
        };
        message_elements.push(el);
    }

    if message_elements.is_empty() {
        message_elements.push(
            container(
                text("No messages yet. Start the conversation!")
                    .style(Color::from_rgb(0.5, 0.5, 0.5))
                    .size(14),
            )
            .width(Length::Fill)
            .height(Length::Fill)
            .center_x()
            .center_y()
            .into(),
        );
    }

    let messages = scrollable(column(message_elements).spacing(3).padding(8))
        .height(Length::Fill);

    let placeholder = if is_connected {
        "Type a message..."
    } else {
        "Offline - messages queued..."
    };

    let input = text_input(placeholder, message_input)
        .on_input(AppMessage::MessageInputChanged)
        .on_submit(AppMessage::SendMessage)
        .padding(12)
        .size(16);

    let send_btn = button(text("Send").size(14))
        .on_press(AppMessage::SendMessage)
        .padding(12);

    let input_row = row![input, send_btn]
        .spacing(8)
        .align_items(Alignment::Center);

    let mut content = column![
        header,
        Space::with_height(4),
    ]
    .spacing(4)
    .padding(12);

    if let Some(banner) = error_banner {
        content = content.push(banner);
    }

    content = content.push(messages);
    content = content.push(Space::with_height(8));
    content = content.push(input_row);

    container(content)
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
}
