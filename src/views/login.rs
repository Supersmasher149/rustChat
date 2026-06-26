//! Login view — username input and login button.

use iced::{
    widget::{button, column, container, text, text_input, Space},
    Alignment, Color, Element, Length,
};

use crate::AppMessage;

/// Renders the login screen with a username input field, login button, and optional error message.
pub fn view<'a>(username: &'a str, error: Option<&'a str>) -> Element<'a, AppMessage> {
    let title = text("Chat App").size(34);

    let input = text_input("Enter your username...", username)
        .on_input(AppMessage::LoginUsernameChanged)
        .on_submit(AppMessage::Login)
        .padding(12)
        .size(18);

    let login_btn = button(text("Login").size(16))
        .on_press(AppMessage::Login)
        .padding(12);

    let mut col = column![
        title,
        Space::with_height(24),
        input,
        Space::with_height(12),
        login_btn,
    ]
    .spacing(8)
    .align_items(Alignment::Center)
    .max_width(360);

    if let Some(msg) = error {
        let error_text = text(msg)
            .style(Color::from_rgb(1.0, 0.2, 0.2))
            .size(14);
        col = column![col, Space::with_height(8), error_text]
            .spacing(8)
            .align_items(Alignment::Center)
            .into();
    }

    container(col)
        .width(Length::Fill)
        .height(Length::Fill)
        .center_x()
        .center_y()
        .into()
}
