use iced::Element;
use iced::widget::row;

use crate::widgets::theme::{self, Icon, button, text};
use crate::widgets::{empty_state, spinner, unavailable_state};
use crate::{Message, PrimeApp, Tab};
use crate::{accounts, aim_trainer, live_match, loadout, settings, shop};

pub(crate) fn tab(app: &PrimeApp, tab: Tab) -> Element<'_, Message> {
    match tab {
        Tab::Accounts => accounts::view::tab(app),
        Tab::Shop => shop::view::tab(app),
        Tab::Loadout => loadout::view::tab(app),
        Tab::AimTrainer => aim_trainer::view::tab(app),
        Tab::Settings => settings::pages::tab(app),
        Tab::LiveMatch => live_match::view::tab(app),
    }
}

/// Whether the tab fills the page, without scrolling: a centred state, or a page sized to the window.
pub(crate) fn fills_page(app: &PrimeApp, tab: Tab) -> bool {
    match tab {
        Tab::Shop => {
            shop::view::fills_page(app)
                || (app.store_summary.is_none()
                    && app.store_request.is_none()
                    && account_view_blocked(app))
        }
        Tab::Loadout => {
            loadout::view::fills_page(app)
                || (app.loadout_summary.is_none()
                    && app.loadout_request.is_none()
                    && account_view_blocked(app))
        }
        Tab::Accounts => accounts::view::fills_page(app),
        Tab::AimTrainer => true,
        Tab::Settings => false,
        Tab::LiveMatch => live_match::view::fills_page(app),
    }
}

/// A tab's menu that stays beside its scrolling page; only Settings has one.
pub(crate) fn side_nav(app: &PrimeApp, tab: Tab) -> Option<Element<'_, Message>> {
    (tab == Tab::Settings).then(|| settings::pages::section_nav(app))
}

/// What Shop or Loadout shows instead of content it can't load yet: no account to load, or the
/// Riot client version still missing.
pub(crate) fn account_view_waiting<'a>(app: &PrimeApp, what: &str) -> Option<Element<'a, Message>> {
    if app.state.accounts.is_empty() {
        return Some(empty_state(
            Icon::Users,
            "No accounts yet",
            format!("Add an account on the Accounts tab to see its {what}."),
        ));
    }
    if app.state.selected_account().is_none() {
        return Some(empty_state(
            Icon::Users,
            "No account selected",
            format!("Select an account to see its {what}."),
        ));
    }
    if !app.client_version_input.trim().is_empty() {
        return None;
    }

    // Riot only answers requests that name the current VALORANT version.
    let fetching = app.client_version_fetching;
    let retry = button(
        row![
            if fetching {
                spinner(app.loading_frame, 14.0, theme::MUTED)
            } else {
                theme::icon(Icon::RefreshCw, 14.0, theme::TEXT)
            },
            text(if fetching {
                "Trying\u{2026}"
            } else {
                "Try again"
            })
            .size(13)
            .font(theme::SEMIBOLD_FONT)
        ]
        .spacing(8)
        .align_y(iced::alignment::Vertical::Center),
    )
    .padding([9, 16])
    .on_press_maybe((!fetching).then_some(Message::RefreshClientVersion));
    Some(unavailable_state(
        Icon::PlugZap,
        if what == "shop" {
            "Shop can't load yet"
        } else {
            "Loadout can't load yet"
        },
        format!(
            "Prime couldn't find out VALORANT's current version, which Riot needs before it \
             sends the {what}. It tries again every 30 seconds."
        ),
        vec![retry.into()],
        None,
    ))
}

/// Shop and Loadout can't load: `account_view_waiting` shows a centred state instead, unless
/// they already have something to show.
fn account_view_blocked(app: &PrimeApp) -> bool {
    app.state.selected_account().is_none() || app.client_version_input.trim().is_empty()
}
