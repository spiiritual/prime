//! The sidebar's status control: what friends see, and the menu to change it.

use iced::widget::{column, container, opaque, row, space};
use iced::{Color, Element, Length, Padding, alignment};
use riot::chat_proxy::PresenceStatus;

use crate::launch::LaunchMessage;
use crate::shell::{ACCOUNT_SWITCHER_WIDTH, filled, menu_item_style, popover_style};
use crate::widgets::anchored_popover_above;
use crate::widgets::theme::{self, button, text};
use crate::{Message, PrimeApp};

const STATUS_MENU_WIDTH: f32 = 280.0;
const STATUS_MENU_GAP: f32 = 4.0;
const OPEN_CONTROL_BORDER: Color = iced::color!(0x3A4250);

impl PrimeApp {
    /// What friends see, and the menu to change it. Before a launch it picks the status the launch
    /// starts with.
    pub(crate) fn status_control(&self) -> Option<Element<'_, Message>> {
        if !self.status_control_visible() {
            return None;
        }
        let status = self.state.presence_status;
        let is_open = self.launch.status_menu_open;

        let control = button(
            row![
                container(presence_mark(status)).center_x(14).center_y(14),
                text(presence_label(status))
                    .size(13)
                    .font(theme::SEMIBOLD_FONT)
                    .width(Length::Fill),
                theme::icon(theme::Icon::ChevronsUpDown, 15.0, theme::MUTED),
            ]
            .spacing(10)
            // The design's row; the 13px label alone is a little shorter.
            .height(16)
            .align_y(alignment::Vertical::Center),
        )
        .padding([10, 12])
        .width(Length::Fill)
        .style(move |_, button_status| status_control_style(button_status, is_open))
        .on_press(Message::Launch(LaunchMessage::ToggleStatusMenu));

        Some(anchored_popover_above(
            control,
            self.status_menu(),
            is_open,
            STATUS_MENU_GAP,
            // Negative, so the wider menu lines up with the control's left edge.
            ACCOUNT_SWITCHER_WIDTH - STATUS_MENU_WIDTH,
        ))
    }

    fn status_menu(&self) -> Element<'_, Message> {
        let current = self.state.presence_status;
        let mut menu = column![].spacing(1).width(Length::Fill);
        for status in PresenceStatus::ALL {
            menu = menu.push(status_menu_item(status, status == current));
        }
        menu = menu
            .push(
                container(
                    container(space())
                        .width(Length::Fill)
                        .height(1)
                        .style(|_| filled(theme::LINE)),
                )
                .padding(Padding {
                    top: 8.0,
                    ..Padding::ZERO
                }),
            )
            .push(
                container(
                    text(if self.launch.chat_proxy.is_some() {
                        "Applies right away. Your next launch starts the same way."
                    } else {
                        "Your next launch starts this way."
                    })
                    .size(12)
                    .color(theme::FAINT)
                    .line_height(iced::widget::text::LineHeight::Absolute(17.0.into())),
                )
                .padding([8, 10])
                .width(Length::Fill),
            );

        // Opaque, so clicks on its gaps don't reach the page it overhangs.
        opaque(
            container(menu)
                .padding(6)
                .width(STATUS_MENU_WIDTH)
                .style(popover_style),
        )
    }
}

pub(crate) fn presence_label(status: PresenceStatus) -> &'static str {
    match status {
        PresenceStatus::Online => "Online",
        PresenceStatus::Mobile => "Mobile",
        PresenceStatus::Invisible => "Invisible",
    }
}

fn presence_description(status: PresenceStatus) -> &'static str {
    match status {
        PresenceStatus::Online => "Friends see you as usual.",
        PresenceStatus::Mobile => "Friends see you on Riot Mobile, not in game.",
        PresenceStatus::Invisible => "Friends see you offline. You can still message them.",
    }
}

pub(crate) fn presence_mark(status: PresenceStatus) -> Element<'static, Message> {
    match status {
        PresenceStatus::Online => container(space())
            .width(9)
            .height(9)
            .style(|_| filled(theme::OK).border(iced::border::rounded(4.5)))
            .into(),
        PresenceStatus::Mobile => theme::icon(theme::Icon::Smartphone, 14.0, theme::MUTED),
        PresenceStatus::Invisible => container(space())
            .width(10)
            .height(10)
            .style(|_| iced::widget::container::Style {
                border: iced::Border {
                    color: theme::MUTED,
                    width: 3.0,
                    radius: 5.0.into(),
                },
                ..Default::default()
            })
            .into(),
    }
}

fn status_menu_item(status: PresenceStatus, is_selected: bool) -> Element<'static, Message> {
    // The design's line heights; the theme's relative 1.21 comes out a pixel short.
    let title = text(presence_label(status))
        .size(13)
        .line_height(iced::widget::text::LineHeight::Absolute(16.0.into()))
        .font(if is_selected {
            theme::SEMIBOLD_FONT
        } else {
            theme::BODY_FONT
        });
    // Only the selected item has one; the others' text runs to the item's edge.
    let check = is_selected.then(|| theme::icon(theme::Icon::Check, 15.0, theme::TEXT));

    button(
        row![
            container(presence_mark(status)).center_x(15).center_y(18),
            column![
                title,
                text(presence_description(status))
                    .size(12)
                    .line_height(iced::widget::text::LineHeight::Absolute(15.0.into()))
                    .color(theme::MUTED)
            ]
            .spacing(2)
            .width(Length::Fill),
            check,
        ]
        .spacing(10)
        .align_y(alignment::Vertical::Top),
    )
    .padding([8, 10])
    .width(Length::Fill)
    .style(move |_, button_status| menu_item_style(button_status, is_selected))
    .on_press(Message::Launch(LaunchMessage::PresenceStatusPicked(status)))
    .into()
}

fn status_control_style(
    status: iced::widget::button::Status,
    is_open: bool,
) -> iced::widget::button::Style {
    let raised = is_open
        || matches!(
            status,
            iced::widget::button::Status::Hovered | iced::widget::button::Status::Pressed
        );
    iced::widget::button::Style {
        background: Some(if raised { theme::RAISED } else { theme::BG }.into()),
        text_color: theme::TEXT,
        border: iced::Border {
            color: if raised {
                OPEN_CONTROL_BORDER
            } else {
                theme::LINE
            },
            width: 1.0,
            radius: 10.0.into(),
        },
        ..Default::default()
    }
}
