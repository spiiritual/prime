//! The launch dialogs, drawn in the shell's dialog frame.

use iced::Element;
use iced::widget::column;
use riot::chat_proxy::PresenceStatus;

use crate::Message;
use crate::launch::{LaunchMessage, StatusLaunchFailure, UnavailableLaunchWarning};
use crate::shell::{dialog, dialog_action, dialog_button, dialog_note};
use crate::widgets::theme;

pub(crate) fn unavailable_launch_prompt_overlay(
    warning: &UnavailableLaunchWarning,
) -> Element<'_, Message> {
    dialog(
        480.0,
        None,
        format!("Launch {} anyway?", warning.display_name),
        Some("Switching accounts restarts Riot Client and VALORANT.".to_string()),
        Some(column![dialog_note(
            theme::Icon::Swords,
            theme::ACCENT,
            warning.reason.as_str(),
        )]),
        vec![
            dialog_button(
                "Cancel",
                Some(Message::Launch(LaunchMessage::CancelUnavailableLaunch)),
            ),
            dialog_action(
                theme::Icon::Play,
                "Launch anyway",
                theme::danger_button_style,
                Some(Message::Launch(LaunchMessage::LaunchAnyway(
                    warning.account_id,
                ))),
            ),
        ],
    )
}

pub(crate) fn status_launch_failed_prompt_overlay(
    failure: &StatusLaunchFailure,
) -> Element<'_, Message> {
    let (step, effect) = match failure.status {
        PresenceStatus::Mobile => ("CAN\u{2019}T SHOW AS MOBILE", "shows you as mobile"),
        _ => ("CAN\u{2019}T GO INVISIBLE", "makes you invisible"),
    };
    dialog(
        480.0,
        Some((step.to_string(), theme::GOLD)),
        format!("Launch {} online?", failure.display_name),
        Some(format!(
            "Prime couldn\u{2019}t start the chat proxy that {effect}, so friends would see you \
             online."
        )),
        Some(column![dialog_note(
            theme::Icon::TriangleAlert,
            theme::GOLD,
            failure.error.as_str(),
        )]),
        vec![
            dialog_button(
                "Cancel",
                Some(Message::Launch(LaunchMessage::CancelStatusLaunch)),
            ),
            dialog_action(
                theme::Icon::Play,
                "Launch online",
                theme::danger_button_style,
                Some(Message::Launch(LaunchMessage::LaunchOnline(
                    failure.account_id,
                ))),
            ),
        ],
    )
}
