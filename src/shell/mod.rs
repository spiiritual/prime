pub(crate) mod tabs;
pub(crate) mod tray;

use iced::widget::image::Handle;
use iced::widget::text::Wrapping;
use iced::widget::{
    Column, Stack, column, container, image, opaque, row, scrollable, space, stack,
};
use iced::{Color, ContentFit, Element, Length, Padding, Theme, alignment};
use riot::chat_proxy::PresenceStatus;
use std::path::PathBuf;

use ::accounts::presets::{GameSettingsProfileMetadata, GameSettingsProfilePurpose};
use ::accounts::profile::AccountProfile;

use crate::accounts::details::{AccountAvailability, Busy};
use crate::launch::{LaunchMessage, StatusLaunchFailure, UnavailableLaunchWarning};
use crate::live_match::data::{MatchPhase, indicator_detail};
use crate::login::LoginMessage;
use crate::login::dialogs::{
    add_account_prompt_overlay, captured_account_overlay, export_account_prompt_overlay,
    import_account_prompt_overlay, login_capture_overlay, recapture_prompt_overlay,
};
use crate::widgets::theme::{self, button, text};
use crate::widgets::{
    account_avatar, anchored_popover, anchored_popover_above, balances_unavailable,
    currency_balance_display, spinner, wallet_skeleton,
};
use crate::{
    Dialog, ImageViewerImage, LoadoutTab, MAIN_PANEL_SCROLLABLE_ID, Message, PendingSettingsChange,
    PresetNamePrompt, PresetNameTarget, PrimeApp, QuitAction, SettingsChange, StatusKind, Tab,
    appear_progress, status_bar_visible, status_spinner_active,
};

/// Without its one-pixel border line.
const SIDEBAR_WIDTH: f32 = 231.0;
const ACCOUNT_SWITCHER_WIDTH: f32 = SIDEBAR_WIDTH - 32.0;
const ACCOUNT_SWITCHER_MENU_TOP_OFFSET: f32 = 60.0;
const ACCOUNT_SWITCHER_MENU_WIDTH: f32 = 280.0;
const POPOVER_BORDER: Color = iced::color!(0x2E3542);
const STATUS_MENU_WIDTH: f32 = 280.0;
const STATUS_MENU_GAP: f32 = 4.0;
const OPEN_CONTROL_BORDER: Color = iced::color!(0x3A4250);
/// Between the Live Match indicator and the status control, tighter than the sidebar's 28 so
/// they read as one group.
const MATCH_STATUS_GAP: f32 = 8.0;
/// Between the status control and the version label, tighter than the sidebar's 28.
const STATUS_VERSION_GAP: f32 = 14.0;
const STATUS_TOAST_MAX_WIDTH: f32 = 640.0;
const TOAST_TIMER_HEIGHT: f32 = 2.0;
const UPDATE_CHANGELOG_MAX_HEIGHT: f32 = 260.0;
/// How far a dialog rises into place as it opens.
const DIALOG_RISE: f32 = 10.0;
/// How far a toast rises into place.
const TOAST_RISE: f32 = 8.0;

impl PrimeApp {
    pub(super) fn view(&self) -> Element<'_, Message> {
        if self.aim_fullscreen() {
            return crate::aim_trainer::view::fullscreen(self);
        }
        let content = row![
            self.sidebar(),
            container(self.main_panel())
                .padding(Padding {
                    top: 28.0,
                    right: 18.0,
                    bottom: 0.0,
                    left: 36.0,
                })
                .width(Length::Fill)
                .height(Length::Fill)
        ]
        .height(Length::Fill);

        let dialog = self.open_dialog().and_then(|dialog| {
            let overlay = match dialog {
                Dialog::AddAccount => {
                    add_account_prompt_overlay(self.login.capture_prompt_valorant_running)
                }
                Dialog::LoginCapture => {
                    login_capture_overlay(self, self.login.login_capture.as_ref()?)
                }
                Dialog::CapturedAccount => {
                    captured_account_overlay(self, self.login.pending_account.as_ref()?)
                }
                Dialog::ImportAccount => import_account_prompt_overlay(self),
                Dialog::ExportAccount => {
                    export_account_prompt_overlay(self.login.exported_account.as_ref()?)
                }
                Dialog::DeleteAccount => {
                    delete_account_prompt_overlay(self.account_by_id(self.confirm_delete_account?)?)
                }
                Dialog::Recapture => recapture_prompt_overlay(
                    self.account_by_id(self.login.confirm_recapture_account?)?,
                    self.login.capture_prompt_valorant_running,
                ),
                Dialog::SettingsChange => {
                    settings_change_prompt_overlay(self, self.confirm_settings_change.as_ref()?)?
                }
                Dialog::DeleteSettingsProfile => {
                    let profile_id = self.confirm_delete_settings_profile.as_ref()?;
                    delete_settings_profile_prompt_overlay(
                        self.settings_profiles
                            .iter()
                            .find(|profile| &profile.id == profile_id)?,
                    )
                }
                Dialog::PresetName => {
                    preset_name_prompt_overlay(self, self.preset_name_prompt.as_ref()?)
                }
                Dialog::UnavailableLaunch => unavailable_launch_prompt_overlay(
                    self.launch.unavailable_launch_warning.as_ref()?,
                ),
                Dialog::Quit => quit_prompt_overlay(self.confirm_quit?),
                Dialog::StatusLaunchFailed => {
                    status_launch_failed_prompt_overlay(self.launch.status_launch_failure.as_ref()?)
                }
                Dialog::AppUpdate => app_update_prompt_overlay(
                    self.app_update_status.prompt_update()?,
                    self.work_blocking_update(),
                ),
                Dialog::BundleDetails => {
                    let bundle = self.open_bundle_details()?;
                    crate::shop::view::bundle_details(
                        self.store_summary.as_ref()?,
                        bundle,
                        self.bundle_art_loading.as_ref() == Some(&bundle.store_id),
                        self.now,
                    )
                }
            };
            // Clicking beside bundle details closes them; other dialogs need a choice.
            let backdrop_press =
                (dialog == Dialog::BundleDetails).then_some(Message::CloseBundleDetails);
            Some((overlay, backdrop_press))
        });

        // One stack whatever is open, with the page always its first layer: wrapping the page
        // only while a layer shows changed the widget tree and reset the page's scroll.
        let mut layers: Stack<'_, Message> = Stack::new()
            .push(content)
            .width(Length::Fill)
            .height(Length::Fill);
        if let Some((overlay, backdrop_press)) = dialog {
            let progress = self
                .dialog_opened
                .map_or(1.0, |(_, since)| appear_progress(since, self.now));
            layers = layers.push(backdrop(progress, backdrop_press)).push(appear(
                overlay,
                progress,
                DIALOG_RISE,
            ));
        } else if let Some(strength) = crate::closing_scrim(self) {
            // A closed dialog's backdrop fades out; it no longer holds back clicks.
            layers = layers.push(Element::from(scrim(strength)));
        }

        // Over the dialogs, so errors from a dialog's action stay readable.
        if status_bar_visible(self) {
            layers = layers.push(
                // Bottom right, lined up with the right edge of the page content.
                container(appear(
                    self.status_toast(),
                    crate::toast_progress(self),
                    TOAST_RISE,
                ))
                .padding(Padding {
                    bottom: 24.0,
                    right: 36.0,
                    ..Padding::ZERO
                })
                .width(Length::Fill)
                .height(Length::Fill)
                .align_x(alignment::Horizontal::Right)
                .align_y(alignment::Vertical::Bottom),
            );
        }

        if crate::image_viewer_enabled()
            && let Some(image) = &self.image_viewer
        {
            layers = layers.push(image_viewer_overlay(image, self.loading_frame));
        }
        layers.into()
    }

    pub(super) fn account_by_id(&self, account_id: ::login::AccountId) -> Option<&AccountProfile> {
        self.state
            .accounts
            .iter()
            .find(|account| account.id == account_id)
    }

    fn sidebar(&self) -> Element<'_, Message> {
        let brand = row![
            theme::sized_icon(theme::Icon::Logo, 30.0, 28.0, theme::TEXT),
            text("prime")
                .size(20)
                .font(theme::DISPLAY_FONT)
                .line_height(theme::DISPLAY_LINE_HEIGHT)
        ]
        .spacing(6)
        .padding([0, 8])
        // The design's height; the 28px logo overhangs it by a pixel each way.
        .height(26)
        .align_y(alignment::Vertical::Center);

        let nav = column![
            self.tab_button(Tab::Accounts),
            self.tab_button(Tab::Shop),
            self.tab_button(Tab::Loadout),
            self.tab_button(Tab::AimTrainer),
            self.tab_button(Tab::Settings),
        ]
        .spacing(2);

        let version = text(format!("v{}", env!("CARGO_PKG_VERSION")))
            .size(11)
            .font(theme::MONO_FONT)
            .line_height(theme::MONO_LINE_HEIGHT)
            .color(theme::FAINT);

        let footer: Element<'_, Message> = match self.status_control() {
            Some(status) => column![
                column![self.live_match_button(), status].spacing(MATCH_STATUS_GAP),
                version
            ]
            .spacing(STATUS_VERSION_GAP)
            .into(),
            None => column![self.live_match_button(), version]
                .spacing(28)
                .into(),
        };

        let sidebar = container(
            column![
                brand,
                self.account_switcher(),
                nav,
                space().height(Length::Fill),
                footer
            ]
            .spacing(28),
        )
        .padding([24, 16])
        .width(SIDEBAR_WIDTH)
        .height(Length::Fill)
        .style(|_| filled(theme::SURFACE));

        row![sidebar, rule(theme::LINE)].into()
    }

    /// The sidebar's live match indicator: a kicker and a detail line while the selected account
    /// is in agent select or a match.
    pub(super) fn live_match_indicator(&self) -> Option<(&'static str, String)> {
        let account = self.state.selected_account()?;
        let (kicker, phase) = match self.account_availability.get(&account.id)? {
            AccountAvailability::Unavailable(Busy::InMatch) => {
                ("IN A MATCH", MatchPhase::InProgress)
            }
            AccountAvailability::Unavailable(Busy::AgentSelect) => {
                ("AGENT SELECT", MatchPhase::AgentSelect)
            }
            _ => return None,
        };
        let detail = self
            .live_match
            .as_ref()
            .filter(|live| live.account_id == account.id && live.phase == phase)
            .map_or_else(|| "View match".to_string(), indicator_detail);
        Some((kicker, detail))
    }

    /// Opens Live Match; outlined in full while it's open, since Live Match has no nav item.
    fn live_match_button(&self) -> Option<Element<'_, Message>> {
        let (kicker, detail) = self.live_match_indicator()?;
        let selected = self.active_tab == Tab::LiveMatch;
        // Static: a pulse would redraw the window for as long as the match lasts.
        let pulse = container(
            container(space())
                .width(6)
                .height(6)
                .style(|_| filled(theme::ACCENT).border(iced::border::rounded(3))),
        )
        .center_x(14)
        .center_y(14)
        .style(|_| {
            filled(Color {
                a: 0x33 as f32 / 255.0,
                ..theme::ACCENT
            })
            .border(iced::border::rounded(7))
        });
        let label = column![
            text(kicker)
                .size(10)
                .font(theme::BOLD_FONT)
                .color(theme::ACCENT),
            text(detail)
                .size(13)
                .font(theme::SEMIBOLD_FONT)
                .wrapping(Wrapping::None),
        ]
        .spacing(1)
        .width(Length::Fill);

        Some(
            button(
                row![
                    pulse,
                    label,
                    theme::icon(theme::Icon::ChevronRight, 15.0, theme::ACCENT)
                ]
                .spacing(10)
                .align_y(alignment::Vertical::Center),
            )
            .padding([10, 12])
            .width(Length::Fill)
            .style(move |_, status| {
                let hovered = matches!(
                    status,
                    iced::widget::button::Status::Hovered | iced::widget::button::Status::Pressed
                );
                iced::widget::button::Style {
                    background: Some(theme::ACCENT_SOFT.into()),
                    text_color: theme::TEXT,
                    border: iced::Border {
                        color: Color {
                            a: if selected || hovered {
                                1.0
                            } else {
                                0x40 as f32 / 255.0
                            },
                            ..theme::ACCENT
                        },
                        width: 1.0,
                        radius: 10.0.into(),
                    },
                    ..Default::default()
                }
            })
            .on_press(Message::TabSelected(Tab::LiveMatch))
            .into(),
        )
    }

    /// What friends see, and the menu to change it. Before a launch it picks the status the launch
    /// starts with.
    fn status_control(&self) -> Option<Element<'_, Message>> {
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

    fn account_switcher(&self) -> Element<'_, Message> {
        anchored_popover(
            self.account_badge(),
            self.account_switcher_menu(),
            self.account_switcher_open,
            ACCOUNT_SWITCHER_MENU_TOP_OFFSET,
            // Negative, so the wider menu lines up with the badge's left edge.
            ACCOUNT_SWITCHER_WIDTH - ACCOUNT_SWITCHER_MENU_WIDTH,
        )
    }

    fn account_badge(&self) -> Element<'_, Message> {
        let account = self.state.selected_account();
        let is_open = self.account_switcher_open;
        let display_name = account
            .map(|account| account.display_name.as_str())
            .unwrap_or("No account");
        let avatar = match account {
            Some(account) => account_avatar(
                &account.display_name,
                self.player_card_art_path(account),
                34.0,
                8.0,
            ),
            None => container(theme::icon(theme::Icon::Users, 17.0, theme::MUTED))
                .center_x(34)
                .center_y(34)
                .style(|_| filled(theme::LINE).border(iced::border::rounded(8)))
                .into(),
        };
        let detail = account.map(account_detail_label).unwrap_or_else(|| {
            if self.state.accounts.is_empty() {
                "Add one to get started"
            } else {
                "Select an account"
            }
            .to_string()
        });

        let content = row![
            avatar,
            column![
                text(display_name)
                    .size(13)
                    .font(theme::SEMIBOLD_FONT)
                    .wrapping(Wrapping::None),
                text(detail)
                    .size(11)
                    .color(theme::MUTED)
                    .wrapping(Wrapping::None)
            ]
            .spacing(2)
            .width(Length::Fill)
            .clip(true),
            theme::icon(theme::Icon::ChevronsUpDown, 16.0, theme::MUTED)
        ]
        .spacing(10)
        .align_y(alignment::Vertical::Center);

        button(content)
            .padding(10)
            .width(ACCOUNT_SWITCHER_WIDTH)
            .style(move |theme, status| account_badge_button_style(theme, status, is_open))
            .on_press_maybe(
                (!self.state.accounts.is_empty()).then_some(Message::ToggleAccountSwitcher),
            )
            .into()
    }

    fn account_switcher_menu(&self) -> Element<'_, Message> {
        let mut menu = column![
            container(
                text("SWITCH ACCOUNT")
                    .size(10)
                    .font(theme::BOLD_FONT)
                    .color(theme::FAINT)
            )
            .padding(Padding {
                top: 6.0,
                right: 10.0,
                bottom: 8.0,
                left: 10.0,
            })
        ]
        .spacing(1)
        .width(Length::Fill);

        for account in &self.state.accounts {
            let is_selected = self.state.selected_account == Some(account.id);
            menu = menu.push(account_switcher_menu_item(
                account,
                is_selected,
                self.rank_icon(account),
                self.player_card_art_path(account),
            ));
        }

        menu = menu
            .push(
                container(space())
                    .width(Length::Fill)
                    .height(1)
                    .style(|_| filled(theme::LINE)),
            )
            .push(menu_action(
                theme::Icon::Plus,
                "Add account",
                Message::Login(LoginMessage::AddAccount),
            ))
            .push(menu_action(
                theme::Icon::Settings2,
                "Manage accounts",
                Message::TabSelected(Tab::Accounts),
            ));

        // Opaque, so clicks on its gaps don't reach the page it overhangs.
        opaque(
            container(menu)
                .padding(6)
                .width(ACCOUNT_SWITCHER_MENU_WIDTH)
                .style(popover_style),
        )
    }

    fn main_panel(&self) -> Element<'_, Message> {
        let active_tab = self.active_tab;
        // The right inset leaves room for the scrollbar. The bottom one stays the same while a toast
        // shows, so a toast never changes the page's height or brings up a scrollbar; toasts go
        // away on their own or with their close button.
        let inset = Padding {
            top: 0.0,
            right: 18.0,
            bottom: 28.0,
            left: 0.0,
        };
        let body = tabs::tab(self, self.active_tab);
        if tabs::fills_page(self, active_tab) {
            let body = container(body).padding(inset);
            // The first-account prompt is the whole page, without a title.
            if active_tab == Tab::Accounts && self.state.accounts.is_empty() {
                return body.into();
            }
            return column![self.main_header(), body]
                .spacing(self.header_gap())
                .into();
        }
        let scroll_body = container(body).padding(inset).width(Length::Fill);

        let page: Element<_> = scrollable(scroll_body)
            .id(MAIN_PANEL_SCROLLABLE_ID)
            .on_scroll(move |viewport| Message::MainPanelScrolled {
                tab: active_tab,
                offset: viewport.absolute_offset(),
            })
            .height(Length::Fill)
            .into();
        let page = match tabs::side_nav(self, active_tab) {
            Some(nav) => row![nav, page].spacing(40).into(),
            None => page,
        };

        column![self.main_header(), page]
            .spacing(self.header_gap())
            .into()
    }

    /// The gap under the page title, which the design varies by screen.
    fn header_gap(&self) -> f32 {
        match self.active_tab {
            Tab::Accounts => 20.0,
            Tab::Loadout if self.active_loadout_tab == LoadoutTab::BattlePass => 22.0,
            _ if tabs::fills_page(self, self.active_tab) => 20.0,
            Tab::LiveMatch => 24.0,
            Tab::Shop => 26.0,
            Tab::Loadout => 20.0,
            Tab::AimTrainer => 20.0,
            Tab::Settings => 32.0,
        }
    }

    fn main_header(&self) -> Element<'_, Message> {
        let title = text(self.active_tab.to_string())
            .size(28)
            .font(theme::DISPLAY_FONT)
            .line_height(theme::DISPLAY_LINE_HEIGHT);

        let trailing = match &self.store_summary {
            _ if self.active_tab == Tab::Loadout => Some(crate::loadout::view::sub_tabs(self)),
            _ if self.active_tab == Tab::Accounts => {
                Some(crate::accounts::view::header_actions(self))
            }
            _ if self.active_tab == Tab::LiveMatch => {
                Some(crate::live_match::view::hidden_details_toggle(self))
            }
            _ if self.active_tab != Tab::Shop => None,
            Some(summary) => Some(currency_balance_display(summary)),
            None if self.store_request.is_some() => Some(wallet_skeleton()),
            None if self.store_error.is_some() => Some(balances_unavailable()),
            None => None,
        };
        let header: Element<_> = match trailing {
            Some(trailing) => row![container(title).width(Length::Fill), trailing]
                .spacing(12)
                .align_y(alignment::Vertical::Center)
                .into(),
            None => title.into(),
        };

        container(header)
            .padding(Padding::ZERO.right(18))
            .width(Length::Fill)
            .into()
    }

    fn status_toast(&self) -> Element<'_, Message> {
        let kind = self.status.kind;
        let lead = if status_spinner_active(self) {
            spinner(self.loading_frame, 15.0, theme::MUTED)
        } else {
            match kind {
                StatusKind::Error => theme::icon(theme::Icon::TriangleAlert, 15.0, theme::ACCENT),
                StatusKind::Success => theme::icon(theme::Icon::CircleCheck, 15.0, theme::OK),
                StatusKind::Warning => theme::icon(theme::Icon::TriangleAlert, 15.0, theme::GOLD),
                StatusKind::Info | StatusKind::Progress => {
                    theme::icon(theme::Icon::Info, 15.0, theme::MUTED)
                }
            }
        };

        // Errors stay until closed, so only they get a close button.
        let close = (kind == StatusKind::Error).then(|| {
            button(theme::hover_icon(
                theme::Icon::X,
                14.0,
                theme::MUTED,
                theme::TEXT,
            ))
            // A 20px target around the 14px icon.
            .padding(3)
            .style(|_, _| iced::widget::button::Style::default())
            .on_press(Message::DismissStatus)
        });

        let content = container(
            row![lead, text(&self.status.text).size(12)]
                .push(close)
                .spacing(10)
                .align_y(alignment::Vertical::Center),
        );
        // A toast that closes by itself shows how long it has left.
        let content: Element<'_, Message> = match crate::status_sink_starts_at(self) {
            Some(sink_at) => stack![
                content.padding(Padding::new(10.0).horizontal(14.0).bottom(13.0)),
                container(toast_timer_bar(
                    self.status_changed_at,
                    sink_at,
                    crate::status_sinking(self),
                    kind,
                ))
                .padding(Padding::ZERO.horizontal(12.0).bottom(5.0))
                .height(Length::Fill)
                .align_y(alignment::Vertical::Bottom)
            ]
            .into(),
            None => content.padding([10, 14]).into(),
        };

        container(content)
            .max_width(STATUS_TOAST_MAX_WIDTH)
            .style(move |theme| status_toast_style(theme, kind))
            .into()
    }

    /// The account's player card art for its avatar, once cached.
    pub(super) fn player_card_art_path(&self, account: &AccountProfile) -> Option<&PathBuf> {
        self.player_card_art
            .get(account.player_card_id.as_ref()?)?
            .small
            .as_ref()
    }

    /// The wide art of the account's player card, for the Accounts banner.
    pub(super) fn player_card_wide_art_path(&self, account: &AccountProfile) -> Option<&PathBuf> {
        self.player_card_art
            .get(account.player_card_id.as_ref()?)?
            .wide
            .as_ref()
    }

    /// The icon for the account's rank, or the Unranked one once it's known to have none.
    pub(super) fn rank_icon(&self, account: &AccountProfile) -> Option<&PathBuf> {
        let tier = match &account.competitive_rank {
            Some(rank) => rank.tier,
            None if self.unranked_accounts.contains(&account.id) => 0,
            None => return None,
        };
        self.rank_icons.get(&tier)
    }

    fn tab_button(&self, tab: Tab) -> Element<'_, Message> {
        let is_selected = self.active_tab == tab;
        let icon = match tab {
            Tab::Accounts => theme::Icon::Users,
            Tab::Shop => theme::Icon::ShoppingBag,
            Tab::Loadout => theme::Icon::Swords,
            Tab::AimTrainer => theme::Icon::Crosshair,
            Tab::Settings => theme::Icon::Settings,
            // Live Match has no nav item; the sidebar's live match indicator opens it.
            Tab::LiveMatch => theme::Icon::ChevronRight,
        };
        let (color, font) = if is_selected {
            (theme::TEXT, theme::SEMIBOLD_FONT)
        } else {
            (theme::MUTED, theme::MEDIUM_FONT)
        };
        let indicator = container(space()).width(3).height(16).style(move |_| {
            let style = filled(if is_selected {
                theme::ACCENT
            } else {
                Color::TRANSPARENT
            });
            style.border(iced::border::rounded(2))
        });

        button(
            row![
                indicator,
                row![
                    theme::icon(icon, 17.0, color),
                    text(tab.to_string())
                        .size(14)
                        .font(font)
                        .line_height(iced::widget::text::LineHeight::Absolute(17.0.into()))
                ]
                .spacing(12)
                .align_y(alignment::Vertical::Center)
            ]
            .spacing(9)
            .align_y(alignment::Vertical::Center),
        )
        .padding(Padding {
            top: 9.0,
            right: 12.0,
            bottom: 9.0,
            left: 0.0,
        })
        .width(Length::Fill)
        .style(move |theme, status| theme::choice_style(theme, status, is_selected))
        .on_press_maybe((!is_selected).then_some(Message::TabSelected(tab)))
        .into()
    }
}

fn account_switcher_menu_item<'a>(
    account: &'a AccountProfile,
    is_selected: bool,
    rank_icon: Option<&PathBuf>,
    avatar_art: Option<&PathBuf>,
) -> Element<'a, Message> {
    let tag = account
        .tag_line
        .as_deref()
        .map(|tag_line| format!("#{tag_line}"));
    let (session, session_color) = if account.has_launcher_session() {
        ("Session captured", theme::MUTED)
    } else {
        ("Login not captured", theme::GOLD)
    };

    let mut name = row![
        text(&account.display_name)
            .size(13)
            .font(theme::SEMIBOLD_FONT)
            .color(theme::TEXT)
            .wrapping(Wrapping::None)
    ]
    .spacing(5);
    if let Some(tag) = tag {
        name = name.push(
            text(tag)
                .size(13)
                .color(theme::FAINT)
                .wrapping(Wrapping::None),
        );
    }

    let mut content = row![
        account_avatar(&account.display_name, avatar_art, 28.0, 7.0),
        column![name, text(session).size(11).color(session_color)]
            .spacing(1)
            .width(Length::Fill)
            .clip(true)
    ]
    .spacing(10)
    .align_y(alignment::Vertical::Center);
    if let Some(path) = rank_icon {
        content = content.push(image(Handle::from_path(path)).width(18).height(18));
    }
    if is_selected {
        content = content.push(theme::icon(theme::Icon::Check, 15.0, theme::ACCENT));
    }

    button(content)
        .padding([7, 10])
        .width(Length::Fill)
        .style(move |_, status| menu_item_style(status, is_selected))
        .on_press_maybe((!is_selected).then_some(Message::SelectAccount(account.id)))
        .into()
}

fn menu_action(
    icon: theme::Icon,
    label: &'static str,
    message: Message,
) -> Element<'static, Message> {
    button(
        row![
            theme::icon(icon, 15.0, theme::MUTED),
            text(label).size(13).color(theme::TEXT)
        ]
        .spacing(10)
        .align_y(alignment::Vertical::Center),
    )
    .padding([8, 10])
    .width(Length::Fill)
    .style(|_, status| menu_item_style(status, false))
    .on_press(message)
    .into()
}

/// The Riot tag and rank under an account's name, falling back to its shard.
fn account_detail_label(account: &AccountProfile) -> String {
    let tag = account
        .tag_line
        .as_deref()
        .map(|tag_line| format!("#{tag_line}"));
    let rank = account
        .competitive_rank
        .as_ref()
        .map(|rank| rank.rank_name.clone());

    match (tag, rank) {
        (Some(tag), Some(rank)) => format!("{tag} · {rank}"),
        (Some(tag), None) => tag,
        (None, Some(rank)) => rank,
        (None, None) => account.shard.to_string(),
    }
}

pub(crate) fn filled(color: Color) -> iced::widget::container::Style {
    iced::widget::container::Style::default().background(color)
}

fn rule(color: Color) -> Element<'static, Message> {
    container(space())
        .width(1)
        .height(Length::Fill)
        .style(move |_| filled(color))
        .into()
}

/// A thin bar that empties as the toast's time runs out, in the toast's colour.
fn toast_timer_bar(
    started: iced::time::Instant,
    sink_at: iced::time::Instant,
    sinking: bool,
    kind: StatusKind,
) -> Element<'static, Message> {
    let color = match kind {
        StatusKind::Success => theme::OK,
        StatusKind::Warning => theme::GOLD,
        _ => theme::MUTED,
    };
    Element::new(ToastTimerBar {
        started,
        sink_at,
        sinking,
        color,
    })
}

/// Redraws itself each frame without a message, so the window isn't rebuilt at the monitor's
/// refresh rate while a toast counts down. When the toast starts sinking out it sends one
/// `StatusTimerTick`, and the app follows every frame from then on.
struct ToastTimerBar {
    started: iced::time::Instant,
    sink_at: iced::time::Instant,
    sinking: bool,
    color: Color,
}

impl iced::advanced::Widget<Message, Theme, iced::Renderer> for ToastTimerBar {
    fn size(&self) -> iced::Size<Length> {
        iced::Size::new(Length::Fill, Length::Fixed(TOAST_TIMER_HEIGHT))
    }

    fn layout(
        &mut self,
        _tree: &mut iced::advanced::widget::Tree,
        _renderer: &iced::Renderer,
        limits: &iced::advanced::layout::Limits,
    ) -> iced::advanced::layout::Node {
        iced::advanced::layout::atomic(limits, Length::Fill, TOAST_TIMER_HEIGHT)
    }

    fn update(
        &mut self,
        _tree: &mut iced::advanced::widget::Tree,
        event: &iced::Event,
        _layout: iced::advanced::Layout<'_>,
        _cursor: iced::advanced::mouse::Cursor,
        _renderer: &iced::Renderer,
        _clipboard: &mut dyn iced::advanced::Clipboard,
        shell: &mut iced::advanced::Shell<'_, Message>,
        _viewport: &iced::Rectangle,
    ) {
        if self.sinking {
            return;
        }
        if let iced::Event::Window(iced::window::Event::RedrawRequested(now)) = event {
            if *now >= self.sink_at {
                shell.publish(Message::StatusTimerTick(*now));
            } else {
                shell.request_redraw();
            }
        }
    }

    fn draw(
        &self,
        _tree: &iced::advanced::widget::Tree,
        renderer: &mut iced::Renderer,
        _theme: &Theme,
        _style: &iced::advanced::renderer::Style,
        layout: iced::advanced::Layout<'_>,
        _cursor: iced::advanced::mouse::Cursor,
        _viewport: &iced::Rectangle,
    ) {
        use iced::advanced::Renderer as _;

        let bounds = layout.bounds();
        let elapsed = iced::time::Instant::now().saturating_duration_since(self.started);
        let left = (1.0 - elapsed.as_secs_f32() / crate::STATUS_FLASH_DURATION.as_secs_f32())
            .clamp(0.0, 1.0);
        renderer.fill_quad(
            iced::advanced::renderer::Quad {
                bounds,
                ..Default::default()
            },
            theme::LINE,
        );
        if left > 0.0 {
            renderer.fill_quad(
                iced::advanced::renderer::Quad {
                    bounds: iced::Rectangle {
                        width: bounds.width * left,
                        ..bounds
                    },
                    ..Default::default()
                },
                self.color,
            );
        }
    }
}

/// The design's toast: a lighter shadow than popovers, and a green, gold or red border for a
/// finished action, a warning or an error.
fn status_toast_style(theme: &Theme, kind: StatusKind) -> iced::widget::container::Style {
    let mut style = popover_style(theme);
    style.shadow = iced::Shadow {
        color: Color::from_rgba8(0, 0, 0, 0.4),
        offset: iced::Vector::new(0.0, 8.0),
        blur_radius: 24.0,
    };
    let tint = match kind {
        StatusKind::Success => Some(theme::OK),
        StatusKind::Warning => Some(theme::GOLD),
        StatusKind::Error => Some(theme::ACCENT),
        StatusKind::Info | StatusKind::Progress => None,
    };
    if let Some(tint) = tint {
        style.border.color = Color {
            a: 0x55 as f32 / 255.0,
            ..tint
        };
    }
    style
}

pub(super) fn popover_style(_: &Theme) -> iced::widget::container::Style {
    iced::widget::container::Style {
        background: Some(theme::RAISED.into()),
        text_color: Some(theme::TEXT),
        border: iced::Border {
            color: POPOVER_BORDER,
            width: 1.0,
            radius: 10.0.into(),
        },
        shadow: iced::Shadow {
            color: Color::from_rgba8(0, 0, 0, 0.6),
            offset: iced::Vector::new(0.0, 12.0),
            blur_radius: 32.0,
        },
        ..Default::default()
    }
}

fn menu_item_style(
    status: iced::widget::button::Status,
    is_selected: bool,
) -> iced::widget::button::Style {
    let background = if is_selected {
        Some(theme::MENU_HOVER.into())
    } else if matches!(
        status,
        iced::widget::button::Status::Hovered | iced::widget::button::Status::Pressed
    ) {
        Some(theme::LINE.into())
    } else {
        None
    };

    iced::widget::button::Style {
        background,
        text_color: theme::TEXT,
        border: iced::border::rounded(7),
        ..Default::default()
    }
}

pub(super) fn presence_label(status: PresenceStatus) -> &'static str {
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

pub(super) fn presence_mark(status: PresenceStatus) -> Element<'static, Message> {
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

fn account_badge_button_style(
    theme: &Theme,
    status: iced::widget::button::Status,
    is_open: bool,
) -> iced::widget::button::Style {
    let status = if is_open {
        iced::widget::button::Status::Hovered
    } else {
        status
    };

    let mut style = theme::button_style(theme, status);
    style.border.radius = 10.0.into();
    style
}

const DIALOG_FOOTER: Color = iced::color!(0x0F1217);
const DIALOG_SCRIM: Color = iced::color!(0x05060A, 0.8);

/// The shared dialog frame: an optional coloured kicker, a title and description, an optional
/// body and a footer of actions, right-aligned, centred over a dark scrim.
pub(crate) fn dialog<'a>(
    width: f32,
    kicker: Option<(String, Color)>,
    title: String,
    description: Option<String>,
    body: Option<Column<'a, Message>>,
    actions: Vec<Element<'a, Message>>,
) -> Element<'a, Message> {
    let mut top = column![].spacing(6).width(Length::Fill);
    if let Some((kicker, color)) = kicker {
        top = top.push(text(kicker).size(10).font(theme::BOLD_FONT).color(color));
    }
    top = top.push(
        text(title)
            .size(21)
            .font(theme::DISPLAY_FONT)
            .line_height(theme::DISPLAY_LINE_HEIGHT),
    );
    if let Some(description) = description {
        top = top.push(text(description).size(13).color(theme::MUTED));
    }

    let mut modal = column![container(top).padding(Padding {
        top: 24.0,
        right: 24.0,
        bottom: 16.0,
        left: 24.0,
    })];

    if let Some(body) = body {
        modal = modal.push(
            container(body.spacing(12).width(Length::Fill)).padding(Padding {
                top: 4.0,
                right: 24.0,
                bottom: 20.0,
                left: 24.0,
            }),
        );
    }

    let footer = container(
        row![space().width(Length::Fill)]
            .extend(actions)
            .spacing(8)
            .align_y(alignment::Vertical::Center),
    )
    .padding([14, 24])
    .width(Length::Fill)
    .style(|_| {
        filled(DIALOG_FOOTER).border(iced::Border {
            radius: iced::border::bottom(15),
            ..Default::default()
        })
    });
    modal = modal.push(horizontal_rule()).push(footer);

    let modal = container(modal)
        .width(width)
        .style(|_| iced::widget::container::Style {
            background: Some(theme::SURFACE.into()),
            text_color: Some(theme::TEXT),
            border: iced::Border {
                color: theme::LINE,
                width: 1.0,
                radius: 16.0.into(),
            },
            shadow: iced::Shadow {
                color: Color::from_rgba8(0, 0, 0, 0.5),
                offset: iced::Vector::new(0.0, 24.0),
                blur_radius: 60.0,
            },
            ..Default::default()
        });

    container(modal).center(Length::Fill).padding(14).into()
}

/// The dark layer behind a dialog, fading in with it. It keeps clicks from the page under it.
fn backdrop(progress: f32, on_press: Option<Message>) -> Element<'static, Message> {
    let layer = scrim(progress);
    match on_press {
        Some(message) => opaque(iced::widget::mouse_area(layer).on_press(message)),
        None => opaque(layer),
    }
}

/// The dialog backdrop's dark layer at `strength`, from 0 to 1.
fn scrim(strength: f32) -> iced::widget::Container<'static, Message> {
    let color = Color {
        a: DIALOG_SCRIM.a * strength,
        ..DIALOG_SCRIM
    };
    container(space())
        .width(Length::Fill)
        .height(Length::Fill)
        .style(move |_| filled(color))
}

/// Rises `rise` pixels into place as `progress` reaches 1. It moves in whole pixels, since text
/// shimmers when drawn between them.
fn appear<'a>(
    content: impl Into<Element<'a, Message>>,
    progress: f32,
    rise: f32,
) -> Element<'a, Message> {
    if progress >= 1.0 {
        return content.into();
    }
    let offset = (rise * (1.0 - progress)).round();
    iced::widget::float(content)
        .translate(move |_, _| iced::Vector::new(0.0, offset))
        .into()
}

fn horizontal_rule() -> Element<'static, Message> {
    container(space())
        .width(Length::Fill)
        .height(1)
        .style(|_| filled(theme::LINE))
        .into()
}

/// The dialog's plain secondary button, such as Cancel.
pub(crate) fn dialog_button(label: &str, on_press: Option<Message>) -> Element<'_, Message> {
    button(text(label).size(13).font(theme::BOLD_FONT))
        .padding([9, 16])
        .on_press_maybe(on_press)
        .into()
}

/// The dialog's main action: an icon and label on a solid fill.
pub(crate) fn dialog_action<'a>(
    icon: theme::Icon,
    label: &'a str,
    style: fn(&Theme, iced::widget::button::Status) -> iced::widget::button::Style,
    on_press: Option<Message>,
) -> Element<'a, Message> {
    button(theme::icon_label(icon, label, theme::BG))
        .padding([9, 16])
        .style(style)
        .on_press_maybe(on_press)
        .into()
}

/// A tinted callout with an icon, for warnings inside a dialog.
pub(crate) fn dialog_note<'a>(
    icon: theme::Icon,
    color: Color,
    message: impl iced::widget::text::IntoFragment<'a>,
) -> Element<'a, Message> {
    container(
        row![
            theme::icon(icon, 14.0, color),
            text(message).size(12).width(Length::Fill)
        ]
        .spacing(10),
    )
    .padding([10, 12])
    .width(Length::Fill)
    .style(move |_| {
        filled(Color { a: 0.08, ..color }).border(iced::Border {
            color: Color { a: 0.27, ..color },
            width: 1.0,
            radius: 8.0.into(),
        })
    })
    .into()
}

/// A labelled input with an optional hint underneath.
pub(crate) fn dialog_field<'a>(
    label: &'a str,
    input: impl Into<Element<'a, Message>>,
    hint: Option<&'a str>,
) -> Element<'a, Message> {
    column![
        text(label)
            .size(12)
            .font(theme::SEMIBOLD_FONT)
            .color(theme::MUTED),
        input.into()
    ]
    .push(hint.map(|hint| text(hint).size(11).color(theme::FAINT)))
    .spacing(6)
    .into()
}

/// The account a dialog acts on: avatar, name and one line of detail.
pub(crate) fn identity_card<'a>(
    avatar_name: &str,
    name: String,
    detail: String,
    detail_font: iced::Font,
) -> Element<'a, Message> {
    container(
        row![
            account_avatar(avatar_name, None, 36.0, 9.0),
            column![
                text(name).size(14).font(theme::SEMIBOLD_FONT),
                text(detail).size(12).font(detail_font).color(theme::MUTED)
            ]
            .spacing(2)
            .width(Length::Fill)
        ]
        .spacing(12)
        .align_y(alignment::Vertical::Center),
    )
    .padding(12)
    .width(Length::Fill)
    .style(|_| filled(theme::RAISED).border(iced::border::rounded(10)))
    .into()
}

/// A saved account's card: its Riot ID, then rank, level and when its login was captured.
pub(crate) fn account_identity_card(account: &AccountProfile) -> Element<'_, Message> {
    let mut detail = Vec::new();
    if let Some(rank) = &account.competitive_rank {
        detail.push(rank.rank_name.clone());
    }
    if let Some(level) = account.account_level.filter(|level| *level > 0) {
        detail.push(format!("Level {level}"));
    }
    detail.push(crate::accounts::view::captured_on_label(account));

    identity_card(
        &account.display_name,
        account
            .riot_id()
            .unwrap_or_else(|| account.display_name.clone()),
        detail.join(" · "),
        theme::BODY_FONT,
    )
}

fn delete_account_prompt_overlay(account: &AccountProfile) -> Element<'_, Message> {
    dialog(
        440.0,
        None,
        format!("Delete {}?", account.display_name),
        Some(
            "This removes the local profile and its captured launcher session. Your Riot account \
             itself isn't affected."
                .to_string(),
        ),
        Some(column![account_identity_card(account)]),
        vec![
            dialog_button("Cancel", Some(Message::CancelDeleteAccount)),
            dialog_action(
                theme::Icon::Trash,
                "Delete account",
                theme::danger_button_style,
                Some(Message::ConfirmDeleteAccount(account.id)),
            ),
        ],
    )
}

fn settings_change_prompt_overlay<'a>(
    app: &'a PrimeApp,
    pending: &'a PendingSettingsChange,
) -> Option<Element<'a, Message>> {
    let account = app
        .state
        .accounts
        .iter()
        .find(|account| account.id == pending.change.account_id())?;
    let name = &account.display_name;

    let (title, details, action) = match &pending.change {
        SettingsChange::Apply { profile_id, .. } => {
            let profile = app
                .settings_profiles
                .iter()
                .find(|profile| &profile.id == profile_id)?;
            let keeps_earlier_original = crate::presets::view::original_settings(app)
                .iter()
                .any(|original| original.source_account_id == account.id);
            let undo = if keeps_earlier_original {
                format!(
                    "{name}'s own settings from before the first preset are still saved, so \
                     Restore will bring those back."
                )
            } else {
                format!("Prime saves {name}'s own settings first, so you can restore them later.")
            };

            (
                format!("Apply {} to {name}?", profile.name),
                format!(
                    "This replaces all of {name}'s VALORANT settings, including audio, with the \
                     preset's. {undo}"
                ),
                "Apply preset",
            )
        }
        SettingsChange::Restore(_) => (
            format!("Restore {name}'s own settings?"),
            format!(
                "This puts back all the VALORANT settings {name} had before a preset was applied."
            ),
            "Restore",
        ),
    };

    let mut body = column![];
    if let Some(warning) = &pending.warning {
        body = body.push(dialog_note(
            theme::Icon::TriangleAlert,
            theme::GOLD,
            warning.as_str(),
        ));
    }
    if pending.check_failed {
        body = body.push(dialog_note(
            theme::Icon::Info,
            theme::MUTED,
            format!("Prime couldn't check whether {name} is in VALORANT."),
        ));
    }
    let action = if pending.warning.is_some() {
        format!("{action} anyway")
    } else {
        action.to_string()
    };

    Some(dialog(
        480.0,
        None,
        title,
        Some(details),
        (pending.warning.is_some() || pending.check_failed).then_some(body),
        vec![
            dialog_button("Cancel", Some(Message::CancelSettingsChange)),
            button(text(action).size(13).font(theme::BOLD_FONT))
                .padding([9, 16])
                .style(theme::primary_button_style)
                .on_press(Message::ConfirmSettingsChange)
                .into(),
        ],
    ))
}

fn delete_settings_profile_prompt_overlay(
    profile: &GameSettingsProfileMetadata,
) -> Element<'_, Message> {
    let (title, details, action) = match profile.purpose {
        GameSettingsProfilePurpose::Profile => (
            format!("Delete {}?", profile.name),
            "This removes the preset from this PC. It doesn't change any account's VALORANT \
             settings.",
            "Delete",
        ),
        GameSettingsProfilePurpose::Backup => (
            format!("Discard {}'s own settings?", profile.source_display_name),
            "The account keeps the settings it has now, and you won't be able to restore the \
             ones it had before.",
            "Discard",
        ),
    };

    dialog(
        440.0,
        None,
        title,
        Some(details.to_string()),
        None,
        vec![
            dialog_button("Cancel", Some(Message::CancelDeleteSettingsProfile)),
            dialog_action(
                theme::Icon::Trash,
                action,
                theme::danger_button_style,
                Some(Message::ConfirmDeleteSettingsProfile),
            ),
        ],
    )
}

fn preset_name_prompt_overlay<'a>(
    app: &'a PrimeApp,
    prompt: &'a PresetNamePrompt,
) -> Element<'a, Message> {
    let (title, details, action) = match &prompt.target {
        PresetNameTarget::New(account_id) => {
            let account = app
                .state
                .accounts
                .iter()
                .find(|account| account.id == *account_id)
                .map_or("this account", |account| account.display_name.as_str());
            (
                "Save preset".to_string(),
                format!("Saves {account}'s current VALORANT settings under this name."),
                "Save",
            )
        }
        PresetNameTarget::Rename(_) => (
            "Rename preset".to_string(),
            "Only the name changes.".to_string(),
            "Rename",
        ),
    };
    let ready = !prompt.name.trim().is_empty();
    let mut input =
        theme::text_input("Preset name", &prompt.name).on_input(Message::PresetNameChanged);
    if ready {
        input = input.on_submit(Message::ConfirmPresetName);
    }

    dialog(
        480.0,
        None,
        title,
        Some(details),
        Some(column![dialog_field("Preset name", input, None)]),
        vec![
            dialog_button("Cancel", Some(Message::CancelPresetName)),
            dialog_action(
                theme::Icon::Check,
                action,
                theme::primary_button_style,
                ready.then_some(Message::ConfirmPresetName),
            ),
        ],
    )
}

fn unavailable_launch_prompt_overlay(warning: &UnavailableLaunchWarning) -> Element<'_, Message> {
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

fn quit_prompt_overlay(action: QuitAction) -> Element<'static, Message> {
    let (title, doing, label) = match action {
        QuitAction::Exit => ("Quit Prime?", "Quitting", "Quit"),
        QuitAction::InstallUpdate => (
            "Restart Prime to update?",
            "Restarting",
            "Download & restart",
        ),
    };
    dialog(
        480.0,
        Some(("CHAT GOES THROUGH PRIME".to_string(), theme::GOLD)),
        title.to_string(),
        Some(format!(
            "VALORANT\u{2019}s chat goes through Prime. {doing} disconnects Riot Client\u{2019}s \
             chat until Riot Client restarts."
        )),
        None,
        vec![
            dialog_button("Cancel", Some(Message::CancelQuit)),
            dialog_action(
                theme::Icon::Power,
                label,
                theme::danger_button_style,
                Some(Message::ConfirmQuit),
            ),
        ],
    )
}

fn status_launch_failed_prompt_overlay(failure: &StatusLaunchFailure) -> Element<'_, Message> {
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

fn app_update_prompt_overlay<'a>(
    update: &'a platform::updater::AvailableUpdate,
    blocking_work: Option<&'static str>,
) -> Element<'a, Message> {
    let mut body = column![];
    if let Some(changelog) = update.changelog.as_deref() {
        body = body.push(app_update_changelog(changelog));
    }
    if let Some(work) = blocking_work {
        body = body.push(dialog_note(
            theme::Icon::Info,
            theme::GOLD,
            format!("Prime restarts to install the update. Wait for {work} first."),
        ));
    }

    dialog(
        500.0,
        Some(("UPDATE".to_string(), theme::OK)),
        format!("Prime {} is available", update.latest_version),
        Some(format!("You're running {}.", update.current_version)),
        (update.changelog.is_some() || blocking_work.is_some()).then_some(body),
        vec![
            dialog_button("Later", Some(Message::DismissAppUpdate)),
            dialog_action(
                theme::Icon::Download,
                "Download & restart",
                theme::success_button_style,
                blocking_work
                    .is_none()
                    .then_some(Message::DownloadAppUpdate),
            ),
        ],
    )
}

fn app_update_changelog(changelog: &str) -> Element<'_, Message> {
    let changelog_scroll = scrollable(
        container(
            text(changelog)
                .size(13)
                .color(theme::MUTED)
                .width(Length::Fill)
                .wrapping(Wrapping::WordOrGlyph),
        )
        .padding(Padding::ZERO.right(12))
        .width(Length::Fill),
    )
    .width(Length::Fill)
    .height(Length::Shrink);

    container(
        column![
            text("CHANGELOG")
                .size(10)
                .font(theme::BOLD_FONT)
                .color(theme::FAINT),
            container(changelog_scroll)
                .width(Length::Fill)
                .max_height(UPDATE_CHANGELOG_MAX_HEIGHT)
                .clip(true)
        ]
        .spacing(10),
    )
    .padding(14)
    .width(Length::Fill)
    .style(|_| {
        filled(theme::BG).border(iced::Border {
            color: theme::LINE,
            width: 1.0,
            radius: 10.0.into(),
        })
    })
    .into()
}

fn image_viewer_overlay(
    image_to_view: &ImageViewerImage,
    loading_frame: usize,
) -> Element<'_, Message> {
    let status: Element<_> = if image_to_view.high_res_loading {
        row![
            spinner(loading_frame, 15.0, theme::MUTED),
            text("Loading full image\u{2026}").size(13)
        ]
        .spacing(8)
        .align_y(alignment::Vertical::Center)
        .into()
    } else if let Some(error) = &image_to_view.high_res_error {
        text(error).size(13).color(theme::ACCENT).into()
    } else {
        text("").into()
    };

    let header = row![
        text(&image_to_view.title)
            .size(18)
            .font(theme::DISPLAY_FONT)
            .line_height(theme::DISPLAY_LINE_HEIGHT)
            .width(Length::Fill),
        status,
        button(theme::icon(theme::Icon::X, 16.0, theme::TEXT))
            .padding(8)
            .on_press(Message::CloseImageViewer)
    ]
    .spacing(12)
    .align_y(alignment::Vertical::Center);

    let viewer = image::viewer(Handle::from_path(image_to_view.path.clone()))
        .width(Length::Fill)
        .height(Length::Fill)
        .content_fit(ContentFit::Contain)
        .min_scale(0.5)
        .max_scale(12.0)
        .scale_step(0.12);

    let prompt = container(
        column![header, viewer]
            .spacing(12)
            .width(Length::Fill)
            .height(Length::Fill),
    )
    .padding(14)
    .width(Length::Fill)
    .height(Length::Fill)
    .style(|_| {
        filled(theme::SURFACE).border(iced::Border {
            color: theme::LINE,
            width: 1.0,
            radius: 16.0.into(),
        })
    });

    opaque(
        container(prompt)
            .padding(28)
            .width(Length::Fill)
            .height(Length::Fill)
            .style(|_| filled(DIALOG_SCRIM)),
    )
}
