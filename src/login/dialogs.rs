//! The add, re-capture, import and export dialogs, drawn in the shell's dialog frame.

use iced::widget::text::Wrapping;
use iced::widget::{checkbox, column, container, rich_text, row, span};
use iced::{Color, Element, Length, Padding, alignment};

use ::accounts::profile::AccountProfile;
use ::login::capture::CapturedAccountDraft;

use crate::login::LoginMessage;
use crate::login::capture::{LoginCapture, LoginCaptureTarget};
use crate::login::transfer::AccountExportOutput;
use crate::shell::{
    account_identity_card, dialog, dialog_action, dialog_button, dialog_field, dialog_note, filled,
    identity_card,
};
use crate::widgets::spinner;
use crate::widgets::theme::{self, button, text};
use crate::{Message, PrimeApp};

fn running_game_note() -> Element<'static, Message> {
    dialog_note(
        theme::Icon::TriangleAlert,
        theme::GOLD,
        "VALORANT is running. Continuing will close it, including any match in progress.",
    )
}

/// One line of what a dialog is about to do, with its icon in a small tile.
fn dialog_point<'a>(icon: theme::Icon, label: &'a str) -> Element<'a, Message> {
    row![
        container(theme::icon(icon, 14.0, theme::MUTED))
            .center(28)
            .style(|_| filled(theme::RAISED).border(iced::border::rounded(8))),
        text(label).size(13).width(Length::Fill)
    ]
    .spacing(10)
    .align_y(alignment::Vertical::Center)
    .into()
}

pub(crate) fn add_account_prompt_overlay(valorant_running: bool) -> Element<'static, Message> {
    // The step people miss, so the box's name stands out.
    let tick_step: Element<'static, Message> = row![
        container(theme::icon(
            theme::Icon::MousePointerClick,
            14.0,
            theme::GOLD
        ))
        .center(28)
        .style(|_| filled(Color {
            a: 0.15,
            ..theme::GOLD
        })
        .border(iced::border::rounded(8))),
        rich_text![
            span::<(), _>("Tick "),
            span("\u{201c}Stay signed in\u{201d}")
                .font(theme::BOLD_FONT)
                .color(theme::GOLD),
            span(" on the sign-in screen, before you sign in"),
        ]
        .size(13)
        .width(Length::Fill),
    ]
    .spacing(10)
    .align_y(alignment::Vertical::Center)
    .into();
    let mut body = column![
        dialog_point(
            theme::Icon::Power,
            "Riot Client and VALORANT will be closed"
        ),
        dialog_point(
            theme::Icon::Eraser,
            "The current remembered login is cleared (other saved accounts are untouched)"
        ),
        tick_step,
    ];

    if valorant_running {
        body = body.push(running_game_note());
    }

    dialog(
        520.0,
        Some(("STEP 1 OF 3".to_string(), theme::ACCENT)),
        "Add a Riot account".to_string(),
        Some("Prime needs a clean Riot Client to capture a new login.".to_string()),
        Some(body),
        vec![
            dialog_button(
                "Cancel",
                Some(Message::Login(LoginMessage::CancelAddAccountCapture)),
            ),
            dialog_action(
                theme::Icon::ArrowRight,
                "Continue",
                theme::primary_button_style,
                Some(Message::Login(LoginMessage::ConfirmAddAccountCapture)),
            ),
        ],
    )
}

/// Shown while a capture waits for a sign-in in Riot Client.
pub(crate) fn login_capture_overlay<'a>(
    app: &'a PrimeApp,
    capture: &'a LoginCapture,
) -> Element<'a, Message> {
    let riot_client_open = capture.wait.is_some();
    let existing = match capture.target {
        LoginCaptureTarget::NewAccount(_) => None,
        LoginCaptureTarget::Existing { account_id, .. } => app
            .state
            .accounts
            .iter()
            .find(|account| account.id == account_id),
    };

    let close_step = if riot_client_open {
        capture_step(
            CaptureStep::Done,
            "Close Riot Client & VALORANT",
            "Done",
            app,
        )
    } else {
        capture_step(
            CaptureStep::Active,
            "Close Riot Client & VALORANT",
            "Closing and clearing the current login\u{2026}",
            app,
        )
    };
    let sign_in_title = "Sign in with \u{201c}Stay signed in\u{201d} ticked";
    let sign_in_step = if capture.unticked() {
        capture_step(
            CaptureStep::Warning,
            "You signed in without \u{201c}Stay signed in\u{201d}",
            "Sign out in Riot Client, then sign in again with the box ticked. Prime is still \
             waiting.",
            app,
        )
    } else if riot_client_open {
        capture_step(
            CaptureStep::Active,
            sign_in_title,
            "Waiting for you to sign in\u{2026}",
            app,
        )
    } else {
        capture_step(
            CaptureStep::Pending(2),
            sign_in_title,
            "Riot Client opens next",
            app,
        )
    };

    let mut steps = column![close_step, sign_in_step];
    if existing.is_none() {
        steps = steps.push(capture_step(
            CaptureStep::Pending(3),
            "Name the account",
            "Choose how it shows in Prime",
            app,
        ));
    }

    let (kicker, title) = match existing {
        Some(account) => (None, format!("Sign in as {}", account.display_name)),
        None => (
            Some(("STEP 2 OF 3".to_string(), theme::ACCENT)),
            "Sign in to Riot Client".to_string(),
        ),
    };

    // Above the steps, so it's read before anything else: without the box Riot Client keeps
    // no login on this PC and there's nothing to capture.
    let (callout_title, callout_detail) = if capture.unticked() {
        (
            "This box, on Riot Client's sign-in screen.",
            "It sits under the password field. Tick it before you sign in.",
        )
    } else {
        (
            "Tick \u{201c}Stay signed in\u{201d} before you sign in.",
            "Without it Riot Client forgets the login when it closes, and Prime has nothing to \
             save.",
        )
    };
    let body = column![stay_signed_in_callout(callout_title, callout_detail), steps].spacing(10);
    let footer_label = if riot_client_open {
        "Waiting for login"
    } else {
        "Closing Riot Client"
    };

    dialog(
        520.0,
        kicker,
        title,
        Some(
            "Sign in with the account in Riot Client. Prime never sees your password.".to_string(),
        ),
        Some(body),
        vec![
            // Cancelling only works once Riot Client is open and the wait has started.
            dialog_button(
                "Cancel",
                riot_client_open.then_some(Message::Login(LoginMessage::CancelLoginCapture)),
            ),
            // The running step already spins, so the footer only says what Prime is doing.
            container(
                text(footer_label)
                    .size(13)
                    .font(theme::BOLD_FONT)
                    .color(theme::MUTED),
            )
            .padding([9, 16])
            .style(|_| filled(theme::RAISED).border(iced::border::rounded(8)))
            .into(),
        ],
    )
}

#[derive(Clone, Copy, PartialEq)]
enum CaptureStep {
    Done,
    Active,
    /// Its number in the list.
    Pending(u8),
    Warning,
}

/// A copy of Riot Client's "Stay signed in" checkbox, ticked, beside why it matters.
fn stay_signed_in_callout<'a>(title: &'a str, detail: &'a str) -> Element<'a, Message> {
    let checkbox = container(
        row![
            container(theme::icon(theme::Icon::Check, 11.0, Color::WHITE))
                .center(15)
                .style(|_| filled(theme::ACCENT).border(iced::border::rounded(3))),
            text("Stay signed in")
                .size(12)
                .font(theme::SEMIBOLD_FONT)
                .color(Color::from_rgb8(0x15, 0x17, 0x1C)),
        ]
        .spacing(8)
        .align_y(alignment::Vertical::Center),
    )
    .padding([8, 11])
    .style(|_| {
        filled(Color::from_rgb8(0xED, 0xEE, 0xF0)).border(iced::Border {
            color: Color {
                a: 0.55,
                ..theme::GOLD
            },
            width: 3.0,
            radius: 7.0.into(),
        })
    });

    container(
        row![
            checkbox,
            column![
                text(title)
                    .size(13)
                    .font(theme::SEMIBOLD_FONT)
                    .color(theme::GOLD),
                text(detail).size(12).color(theme::MUTED),
            ]
            .spacing(2)
            .width(Length::Fill),
        ]
        .spacing(14)
        .align_y(alignment::Vertical::Center),
    )
    .padding([12, 14])
    .style(|_| {
        filled(Color {
            a: 0.1,
            ..theme::GOLD
        })
        .border(iced::Border {
            color: Color {
                a: 0.5,
                ..theme::GOLD
            },
            width: 1.0,
            radius: 10.0.into(),
        })
    })
    .into()
}

fn capture_step<'a>(
    state: CaptureStep,
    label: &'a str,
    detail: &'a str,
    app: &PrimeApp,
) -> Element<'a, Message> {
    let badge: Element<_> = match state {
        CaptureStep::Done => container(theme::icon(theme::Icon::Check, 13.0, theme::OK))
            .center(24)
            .style(|_| {
                filled(Color {
                    a: 0.15,
                    ..theme::OK
                })
                .border(iced::border::rounded(12))
            })
            .into(),
        CaptureStep::Active => container(spinner(app.loading_frame, 13.0, theme::ACCENT))
            .center(24)
            .style(|_| {
                filled(theme::ACCENT_SOFT).border(iced::Border {
                    color: theme::ACCENT,
                    width: 1.0,
                    radius: 12.0.into(),
                })
            })
            .into(),
        CaptureStep::Pending(number) => container(
            text(number.to_string())
                .size(11)
                .font(theme::BOLD_FONT)
                .color(theme::FAINT),
        )
        .center(24)
        .style(|_| filled(theme::RAISED).border(iced::border::rounded(12)))
        .into(),
        CaptureStep::Warning => {
            container(theme::icon(theme::Icon::TriangleAlert, 13.0, theme::GOLD))
                .center(24)
                .style(|_| {
                    filled(Color {
                        a: 0.12,
                        ..theme::GOLD
                    })
                    .border(iced::Border {
                        color: theme::GOLD,
                        width: 1.0,
                        radius: 12.0.into(),
                    })
                })
                .into()
        }
    };
    let (label_color, detail_color) = match state {
        CaptureStep::Done => (theme::TEXT, theme::FAINT),
        CaptureStep::Active => (theme::TEXT, theme::ACCENT),
        CaptureStep::Pending(_) => (theme::MUTED, theme::FAINT),
        CaptureStep::Warning => (theme::TEXT, theme::GOLD),
    };

    row![
        badge,
        column![
            text(label)
                .size(13)
                .font(theme::SEMIBOLD_FONT)
                .color(label_color),
            text(detail).size(12).color(detail_color)
        ]
        .spacing(2)
    ]
    .spacing(12)
    .padding([10, 0])
    .align_y(alignment::Vertical::Center)
    .into()
}

/// Asks for a display name once a capture has found the account's login.
pub(crate) fn captured_account_overlay<'a>(
    app: &'a PrimeApp,
    draft: &'a CapturedAccountDraft,
) -> Element<'a, Message> {
    let riot_id = draft
        .riot_id()
        .unwrap_or_else(|| "Riot ID not captured".to_string());
    let avatar_name = draft.game_name.as_deref().unwrap_or(&riot_id);
    let puuid = short_puuid(&draft.puuid);

    let mut body = column![
        identity_card(
            avatar_name,
            riot_id.clone(),
            format!("PUUID {puuid} \u{b7} {} shard", draft.shard),
            theme::MONO_FONT,
        ),
        dialog_field(
            "Display name",
            theme::text_input("Display name", &app.login.new_display_name)
                .on_input(|value| Message::Login(LoginMessage::NewDisplayNameChanged(value)))
                .on_submit(Message::Login(LoginMessage::ConfirmCapturedAccount)),
            Some("Shown in Prime only."),
        )
    ];
    body = body.push(save_settings_on_add_checkbox(app));

    dialog(
        520.0,
        None,
        "Login captured".to_string(),
        Some(
            "Riot Client remembered the login. Give the account a name you'll recognise."
                .to_string(),
        ),
        Some(body),
        vec![
            dialog_button(
                "Cancel",
                Some(Message::Login(LoginMessage::CancelCapturedAccount)),
            ),
            dialog_action(
                theme::Icon::Check,
                "Save account",
                theme::primary_button_style,
                (!app.login.new_display_name.trim().is_empty())
                    .then_some(Message::Login(LoginMessage::ConfirmCapturedAccount)),
            ),
        ],
    )
}

fn save_settings_on_add_checkbox(app: &PrimeApp) -> Element<'_, Message> {
    checkbox(app.login.save_settings_on_add)
        .label("Save this account's VALORANT settings as a preset")
        .on_toggle(|value| Message::Login(LoginMessage::SaveSettingsOnAddToggled(value)))
        .text_size(13)
        .into()
}

/// The first and last four characters, which is enough to tell PUUIDs apart at a glance.
fn short_puuid(puuid: &str) -> String {
    let characters: Vec<char> = puuid.chars().collect();
    if characters.len() <= 10 {
        return puuid.to_string();
    }

    let start: String = characters[..4].iter().collect();
    let end: String = characters[characters.len() - 4..].iter().collect();
    format!("{start}\u{2026}{end}")
}

pub(crate) fn import_account_prompt_overlay(app: &PrimeApp) -> Element<'_, Message> {
    let import_ready =
        !app.login.import_account_in_progress && !app.login.import_account_input.trim().is_empty();
    let mut import_input =
        theme::text_input("Paste account export", &app.login.import_account_input)
            .font(theme::MONO_FONT)
            .line_height(theme::MONO_LINE_HEIGHT)
            .size(12)
            // The design's 96px box with the export on its first line.
            .padding(Padding {
                top: 10.0,
                right: 12.0,
                bottom: 68.0,
                left: 12.0,
            });

    if !app.login.import_account_in_progress {
        import_input = import_input
            .on_input(|value| Message::Login(LoginMessage::ImportAccountInputChanged(value)));

        if import_ready {
            import_input =
                import_input.on_submit(Message::Login(LoginMessage::ConfirmImportAccount));
        }
    }

    dialog(
        520.0,
        None,
        "Import account".to_string(),
        Some("Paste an account export from another Prime install.".to_string()),
        Some(column![dialog_field("Account export", import_input, None)]),
        vec![
            dialog_button(
                "Cancel",
                (!app.login.import_account_in_progress)
                    .then_some(Message::Login(LoginMessage::CancelImportAccount)),
            ),
            if app.login.import_account_in_progress {
                button(
                    row![
                        spinner(app.loading_frame, 15.0, theme::BG),
                        text("Importing\u{2026}")
                            .size(13)
                            .font(theme::SEMIBOLD_FONT)
                            .color(theme::BG)
                    ]
                    .spacing(8)
                    .align_y(alignment::Vertical::Center),
                )
                .padding([9, 16])
                .style(theme::primary_button_style)
                .into()
            } else {
                dialog_action(
                    theme::Icon::Download,
                    if app.login.import_account_in_progress {
                        "Importing\u{2026}"
                    } else {
                        "Import"
                    },
                    theme::primary_button_style,
                    import_ready.then_some(Message::Login(LoginMessage::ConfirmImportAccount)),
                )
            },
        ],
    )
}

pub(crate) fn export_account_prompt_overlay(export: &AccountExportOutput) -> Element<'_, Message> {
    let export_field = container(
        row![
            text(&export.masked_payload)
                .size(12)
                .font(theme::MONO_FONT)
                .line_height(theme::MONO_LINE_HEIGHT)
                .color(theme::MUTED)
                .width(Length::Fill)
                .wrapping(Wrapping::None),
            button(text("Copy").size(11).font(theme::SEMIBOLD_FONT))
                .padding([4, 10])
                .on_press(Message::Login(LoginMessage::CopyAccountExport))
        ]
        .spacing(8)
        .align_y(alignment::Vertical::Center),
    )
    .padding(Padding {
        top: 6.0,
        right: 6.0,
        bottom: 6.0,
        left: 12.0,
    })
    .clip(true)
    .style(|_| {
        filled(theme::BG).border(iced::Border {
            color: theme::LINE,
            width: 1.0,
            radius: 8.0.into(),
        })
    });

    dialog(
        520.0,
        None,
        format!("Export {}", export.display_name),
        Some(
            "Only paste this into your own Prime install. Copying keeps it out of Windows \
             clipboard history."
                .to_string(),
        ),
        Some(column![
            export_field,
            dialog_note(
                theme::Icon::TriangleAlert,
                theme::ACCENT,
                format!(
                    "Anyone with this export can sign in to {} without its password.",
                    export.display_name
                ),
            )
        ]),
        vec![dialog_button(
            "Close",
            Some(Message::Login(LoginMessage::CloseAccountExport)),
        )],
    )
}

pub(crate) fn recapture_prompt_overlay(
    account: &AccountProfile,
    valorant_running: bool,
) -> Element<'_, Message> {
    let mut body = column![account_identity_card(account)];
    if valorant_running {
        body = body.push(running_game_note());
    }

    dialog(
        460.0,
        None,
        format!("Re-capture login for {}?", account.display_name),
        Some(format!(
            "Prime will close Riot Client, clear its current login and wait for you to sign in \
             as {} again. Tick \u{201c}Stay signed in\u{201d} before you sign in. If you sign in \
             to a different Riot account, the saved login is left unchanged.",
            account.display_name
        )),
        Some(body),
        vec![
            dialog_button(
                "Cancel",
                Some(Message::Login(LoginMessage::CancelLauncherSessionLogin)),
            ),
            dialog_action(
                theme::Icon::ArrowRight,
                "Continue",
                theme::primary_button_style,
                Some(Message::Login(LoginMessage::StartLauncherSessionLogin(
                    account.id,
                ))),
            ),
        ],
    )
}
