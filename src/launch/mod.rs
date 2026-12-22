//! Launching VALORANT as a saved account, and the chat proxy launches go through.

pub(crate) mod dialogs;
pub(crate) mod status_menu;

use iced::Task;
use riot::chat_proxy::{ChatProxy, PresenceStatus};
use riot::launch::{check_riot_client_window_visible, start_chat_proxy, valorant_is_running};

use ::accounts::profile::AccountProfile;
use ::login::AccountId;
use ::login::switch::{LaunchAccountResult, launch_account};

use crate::accounts::details::{
    AccountActivityCheck, AccountAvailability, fetch_account_availability,
};
use crate::{Message, PrimeApp, Status, Tab};

/// What a launch in flight, its dialogs, the chat proxy and the status menu hold.
#[derive(Clone, Debug, Default)]
pub(crate) struct LaunchUi {
    pub(crate) launch_preflight_account: Option<AccountId>,
    pub(crate) unavailable_launch_warning: Option<UnavailableLaunchWarning>,
    pub(crate) launching_account: Option<AccountId>,
    pub(crate) launch_progress_checking: bool,
    /// Riot Client's window is up and the launch waits for VALORANT's.
    pub(crate) launch_client_open: bool,
    /// The chat proxy the last launch went through. Dropping it stops the proxy.
    pub(crate) chat_proxy: Option<ChatProxy>,
    pub(crate) riot_client_checking: bool,
    pub(crate) status_launch_failure: Option<StatusLaunchFailure>,
    pub(crate) status_menu_open: bool,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct UnavailableLaunchWarning {
    pub(crate) account_id: AccountId,
    pub(crate) display_name: String,
    pub(crate) reason: String,
}

/// A launch stopped because the chat proxy couldn't start while the saved status isn't Online.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct StatusLaunchFailure {
    pub(crate) account_id: AccountId,
    pub(crate) display_name: String,
    pub(crate) status: PresenceStatus,
    pub(crate) error: String,
}

#[derive(Clone, Debug)]
pub(crate) enum LaunchMessage {
    LaunchAccount(AccountId),
    /// Preflight result for a launch, and whether VALORANT was already running.
    LaunchPreflightChecked(AccountActivityCheck, bool),
    CancelUnavailableLaunch,
    LaunchAnyway(AccountId),
    /// The chat proxy for a launch of this account started, or why it couldn't.
    ChatProxyStarted(AccountId, Result<ChatProxy, String>),
    /// Launches without the chat proxy, from the "Can't go invisible" dialog.
    LaunchOnline(AccountId),
    CancelStatusLaunch,
    RiotClientTick,
    RiotClientChecked(bool),
    ToggleStatusMenu,
    PresenceStatusPicked(PresenceStatus),
    LaunchProgressTick,
    LaunchProgressChecked(Result<bool, String>),
    LaunchFinished(Result<LaunchAccountResult, String>),
}

impl PrimeApp {
    pub(crate) fn update_launch(&mut self, message: LaunchMessage) -> Task<Message> {
        match message {
            LaunchMessage::LaunchAccount(id) => self.launch_account(id),
            LaunchMessage::LaunchPreflightChecked(check, valorant_running) => {
                self.launch_preflight_checked(check, valorant_running)
            }
            LaunchMessage::CancelUnavailableLaunch => self.cancel_unavailable_launch(),
            LaunchMessage::LaunchAnyway(id) => self.launch_anyway(id),
            LaunchMessage::ChatProxyStarted(account_id, result) => {
                self.chat_proxy_started(account_id, result)
            }
            LaunchMessage::LaunchOnline(account_id) => self.launch_online(account_id),
            LaunchMessage::CancelStatusLaunch => self.cancel_status_launch(),
            LaunchMessage::RiotClientTick => self.riot_client_tick(),
            LaunchMessage::RiotClientChecked(riot_client_running) => {
                self.riot_client_checked(riot_client_running)
            }
            LaunchMessage::ToggleStatusMenu => self.toggle_status_menu(),
            LaunchMessage::PresenceStatusPicked(status) => self.presence_status_picked(status),
            LaunchMessage::LaunchProgressTick => self.launch_progress_tick(),
            LaunchMessage::LaunchProgressChecked(result) => self.launch_progress_checked(result),
            LaunchMessage::LaunchFinished(result) => self.launch_finished(result),
        }
    }

    fn launch_account(&mut self, id: AccountId) -> Task<Message> {
        if self.launch.launching_account.is_some() || self.launch.launch_preflight_account.is_some()
        {
            return Task::none();
        }

        if self.update_blocks_new_work() {
            return Task::none();
        }

        if self.login.launcher_capture_in_progress {
            self.set_status(Status::error(
                "Wait for the login capture to finish before launching VALORANT",
            ));
            return Task::none();
        }

        let Some(account) = self
            .state
            .accounts
            .iter()
            .find(|account| account.id == id)
            .cloned()
        else {
            self.set_status(Status::error("Account profile no longer exists"));
            return Task::none();
        };

        let summary = account.summary();

        // Riot Client would otherwise start on whichever account it last remembered.
        if !account.has_launcher_session() {
            self.set_status(Status::error(format!(
                "Could not launch {summary}: capture its login first (... > Re-capture login)"
            )));
            return Task::none();
        }

        self.close_account_surfaces();
        self.launch.unavailable_launch_warning = None;
        self.launch.launch_preflight_account = Some(id);
        self.clear_progress_status();

        Task::perform(
            check_account_in_game(account, self.client_version_input.clone()),
            |(check, valorant_running)| {
                Message::Launch(LaunchMessage::LaunchPreflightChecked(
                    check,
                    valorant_running,
                ))
            },
        )
    }

    fn launch_preflight_checked(
        &mut self,
        check: AccountActivityCheck,
        valorant_running: bool,
    ) -> Task<Message> {
        if self.launch.launch_preflight_account != Some(check.account_id) {
            return Task::none();
        }

        self.launch.launch_preflight_account = None;
        self.account_availability
            .insert(check.account_id, check.availability.clone());
        self.account_availability_checked_at
            .insert(check.account_id, iced::time::Instant::now());

        let Some(account) = self
            .state
            .accounts
            .iter()
            .find(|account| account.id == check.account_id)
            .cloned()
        else {
            self.set_status(Status::error("Account profile no longer exists"));
            return Task::none();
        };

        let decision = launch_preflight_decision(&check.availability);
        let mut warnings = Vec::new();
        if valorant_running {
            warnings.push(format!(
                "VALORANT is already running. Launching {} will close it, including any match in progress.",
                account.display_name
            ));
        }
        if decision == LaunchPreflightDecision::WarnUnavailable
            && let Some(reason) = check.availability.unavailable_reason()
        {
            warnings.push(format!(
                "This account appears unavailable ({reason}). Launching may interrupt that active VALORANT session."
            ));
        }

        if !warnings.is_empty() {
            self.launch.unavailable_launch_warning = Some(UnavailableLaunchWarning {
                account_id: account.id,
                display_name: account.display_name,
                reason: warnings.join(" "),
            });
            // The warning dialog asks instead.
            self.clear_progress_status();
            return Task::none();
        }

        match decision {
            LaunchPreflightDecision::WarnUnavailable => {
                self.set_status(Status::warning(
                    "Account appears unavailable; confirm launch to continue",
                ));
                Task::none()
            }
            LaunchPreflightDecision::Launch => self.start_account_launch(account),
            LaunchPreflightDecision::LaunchInconclusive => {
                let summary = account.summary();
                let launch = self.start_account_launch(account);
                // The button can't say the check failed, so this stays a toast.
                self.set_status(Status::warning(format!(
                    "Couldn't check whether {summary} is in a match; launching anyway"
                )));
                launch
            }
        }
    }

    fn cancel_unavailable_launch(&mut self) -> Task<Message> {
        cancel_unavailable_launch_state(
            &mut self.launch.unavailable_launch_warning,
            &mut self.launch.launch_preflight_account,
            &mut self.launch.launching_account,
            &mut self.launch.launch_progress_checking,
        );
        self.clear_progress_status();
        Task::none()
    }

    fn launch_anyway(&mut self, id: AccountId) -> Task<Message> {
        if self.launch.launching_account.is_some() || self.launch.launch_preflight_account.is_some()
        {
            return Task::none();
        }

        if self.login.launcher_capture_in_progress {
            self.set_status(Status::error(
                "Wait for the login capture to finish before launching VALORANT",
            ));
            return Task::none();
        }

        let Some(warning) = self.launch.unavailable_launch_warning.take() else {
            return Task::none();
        };

        if warning.account_id != id {
            self.launch.unavailable_launch_warning = Some(warning);
            return Task::none();
        }

        let Some(account) = self
            .state
            .accounts
            .iter()
            .find(|account| account.id == id)
            .cloned()
        else {
            self.set_status(Status::error("Account profile no longer exists"));
            return Task::none();
        };

        self.start_account_launch(account)
    }

    fn chat_proxy_started(
        &mut self,
        account_id: AccountId,
        result: Result<ChatProxy, String>,
    ) -> Task<Message> {
        // Cancelled or replaced while the proxy started; dropping it stops it.
        if self.launch.launching_account != Some(account_id) {
            return Task::none();
        }
        let Some(account) = self.account_by_id(account_id).cloned() else {
            self.launch.launching_account = None;
            self.set_status(Status::error("Account profile no longer exists"));
            return Task::none();
        };

        match result {
            Ok(proxy) => {
                let port = proxy.config_port();
                self.launch.chat_proxy = Some(proxy);
                self.run_account_launch(account, Some(port))
            }
            Err(error) if !self.state.presence_status.is_online() => {
                self.launch.launching_account = None;
                self.launch.launch_progress_checking = false;
                self.clear_progress_status();
                self.close_popovers();
                self.launch.status_launch_failure = Some(StatusLaunchFailure {
                    account_id,
                    display_name: account.display_name,
                    status: self.state.presence_status,
                    error,
                });
                Task::none()
            }
            Err(error) => {
                // Online looks the same without the proxy; only changing it needs one.
                // The launch restarts Riot Client, so the last proxy has nothing left to carry.
                self.launch.chat_proxy = None;
                let launch = self.run_account_launch(account, None);
                self.set_status(Status::warning(format!(
                    "Your status can't be changed this session. {error}"
                )));
                launch
            }
        }
    }

    fn launch_online(&mut self, account_id: AccountId) -> Task<Message> {
        if self.launch.launching_account.is_some() || self.launch.launch_preflight_account.is_some()
        {
            return Task::none();
        }
        let Some(failure) = self.launch.status_launch_failure.take() else {
            return Task::none();
        };
        if failure.account_id != account_id {
            self.launch.status_launch_failure = Some(failure);
            return Task::none();
        }
        let Some(account) = self.account_by_id(account_id).cloned() else {
            self.set_status(Status::error("Account profile no longer exists"));
            return Task::none();
        };

        self.launch.launching_account = Some(account_id);
        self.launch.launch_progress_checking = false;
        // The launch restarts Riot Client, so the last proxy has nothing left to carry.
        self.launch.chat_proxy = None;
        self.run_account_launch(account, None)
    }

    fn cancel_status_launch(&mut self) -> Task<Message> {
        self.launch.status_launch_failure = None;
        Task::none()
    }

    fn riot_client_tick(&mut self) -> Task<Message> {
        if self.launch.chat_proxy.is_none() || self.launch.riot_client_checking {
            return Task::none();
        }
        self.launch.riot_client_checking = true;
        Task::perform(
            async { riot::local_client::riot_client_running() },
            |running| Message::Launch(LaunchMessage::RiotClientChecked(running)),
        )
    }

    fn riot_client_checked(&mut self, riot_client_running: bool) -> Task<Message> {
        self.launch.riot_client_checking = false;
        // Riot Client closed, so nothing will connect through this proxy again. During a
        // launch it may not have started yet.
        if !riot_client_running
            && self.launch.launching_account.is_none()
            && self.launch.chat_proxy.is_some()
        {
            log::info!("Riot Client closed");
            self.launch.chat_proxy = None;
        }
        if !self.status_control_visible() {
            self.launch.status_menu_open = false;
        }
        Task::none()
    }

    fn toggle_status_menu(&mut self) -> Task<Message> {
        let open = !self.launch.status_menu_open && self.status_control_visible();
        self.close_popovers();
        self.launch.status_menu_open = open;
        Task::none()
    }

    fn presence_status_picked(&mut self, status: PresenceStatus) -> Task<Message> {
        self.launch.status_menu_open = false;
        // Loading accounts.json would undo a change made before it arrives.
        if !self.accounts_loaded || self.state.presence_status == status {
            return Task::none();
        }
        self.state.presence_status = status;
        if let Some(proxy) = &self.launch.chat_proxy {
            proxy.set_status(status);
        }
        self.save_task()
    }

    fn launch_progress_tick(&mut self) -> Task<Message> {
        if self.launch.launching_account.is_none() || self.launch.launch_progress_checking {
            return Task::none();
        }

        self.launch.launch_progress_checking = true;
        Task::perform(check_riot_client_window_visible(), |result| {
            Message::Launch(LaunchMessage::LaunchProgressChecked(result))
        })
    }

    fn launch_progress_checked(&mut self, result: Result<bool, String>) -> Task<Message> {
        self.launch.launch_progress_checking = false;

        if self.launch.launching_account.is_none() {
            return Task::none();
        }

        if matches!(result, Ok(true)) {
            self.launch.launch_client_open = true;
        }

        Task::none()
    }

    fn launch_finished(&mut self, result: Result<LaunchAccountResult, String>) -> Task<Message> {
        match result {
            Ok(result) => {
                let launched_account = self.launch.launching_account.take();
                self.launch.launch_progress_checking = false;
                let mut saved_backup =
                    self.store_previous_account_backup(result.previous_account_backup);

                if let (Some(account_id), Some(backup)) = (launched_account, result.synced_backup)
                    && let Some(account) = self
                        .state
                        .accounts
                        .iter_mut()
                        .find(|account| account.id == account_id)
                {
                    account.launcher_session = Some(backup);
                    saved_backup = true;
                }

                match (result.sync_warning, result.previous_account_sync_warning) {
                    (Some(warning), _) => self.set_status(Status::error(format!(
                        "Could not sync launcher session after VALORANT window detected: {warning}"
                    ))),
                    (None, Some(warning)) => self.set_status(Status::error(format!(
                        "VALORANT window detected, but the previous account's login could not be saved: {warning}"
                    ))),
                    (None, None) => self.clear_progress_status(),
                }

                if saved_backup {
                    self.save_task()
                } else {
                    Task::none()
                }
            }
            Err(error) => {
                self.launch.launching_account = None;
                self.launch.launch_progress_checking = false;
                self.launch.chat_proxy = None;
                self.set_status(Status::error(format!("Launch failed: {error}")));
                Task::none()
            }
        }
    }

    fn start_account_launch(&mut self, account: AccountProfile) -> Task<Message> {
        let id = account.id;
        let selection_changed = self.state.selected_account != Some(id);
        self.state.select_account(id);
        // Dialogs were closed when the launch was asked for; any open now were opened since.
        self.launch.unavailable_launch_warning = None;
        self.clear_progress_status();
        self.launch.launching_account = Some(id);
        self.launch.launch_progress_checking = false;
        self.launch.launch_client_open = false;

        // Shop and Loadout show the selected account, so they reload when launching switched it.
        let reload = if selection_changed {
            self.clear_selected_account_views();
            match self.active_tab {
                Tab::Shop | Tab::Loadout | Tab::LiveMatch => self.load_active_tab(),
                Tab::Accounts | Tab::Settings | Tab::AimTrainer => Task::none(),
            }
        } else {
            Task::none()
        };

        let launch = if self.routes_chat() {
            Task::perform(
                start_chat_proxy(self.state.presence_status),
                move |result| Message::Launch(LaunchMessage::ChatProxyStarted(id, result)),
            )
        } else {
            // The launch restarts Riot Client, so the last proxy has nothing left to carry.
            self.launch.chat_proxy = None;
            let launch = self.run_account_launch(account, None);
            if !self.state.presence_status.is_online() {
                self.set_status(Status::warning(if crate::CHAT_PROXY_PAUSED {
                    "Friends see you online: the invisible status is paused in this version"
                } else {
                    "Friends see you online: routing chat through Prime is off in Settings, so \
                     your saved status doesn't apply"
                }));
            }
            launch
        };

        Task::batch([self.save_task(), launch, reload])
    }

    /// Restores the account's login and launches VALORANT, through the chat proxy on
    /// `config_port` when there is one.
    fn run_account_launch(
        &mut self,
        account: AccountProfile,
        config_port: Option<u16>,
    ) -> Task<Message> {
        let riot_client_path = self.state.riot_client_path.clone();
        // Only a Riot Client window seen from here on is the one this launch opens.
        self.launch.launch_client_open = false;
        let backup = account.launcher_session.clone();
        let saved_sessions = self.saved_launcher_sessions();

        Task::perform(
            async move { launch_account(riot_client_path, config_port, backup, saved_sessions).await },
            |result| Message::Launch(LaunchMessage::LaunchFinished(result)),
        )
    }

    pub(crate) fn launch_in_progress(&self) -> bool {
        self.launch.launching_account.is_some() || self.launch.launch_preflight_account.is_some()
    }

    /// Whether the status control shows: once accounts.json has loaded, whenever launches go
    /// through the chat proxy, so the status can be picked before a launch starts with it, or a
    /// proxy still runs after the setting was turned off. A running proxy takes a change at once.
    pub(crate) fn status_control_visible(&self) -> bool {
        self.accounts_loaded && (self.routes_chat() || self.launch.chat_proxy.is_some())
    }

    /// Whether the next launch goes through the chat proxy.
    pub(crate) fn routes_chat(&self) -> bool {
        !crate::CHAT_PROXY_PAUSED && self.state.chat_proxy
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum LaunchPreflightDecision {
    Launch,
    LaunchInconclusive,
    WarnUnavailable,
}

pub(crate) fn launch_preflight_decision(
    availability: &AccountAvailability,
) -> LaunchPreflightDecision {
    match availability {
        AccountAvailability::Available => LaunchPreflightDecision::Launch,
        AccountAvailability::Unavailable(_) => LaunchPreflightDecision::WarnUnavailable,
        AccountAvailability::Unknown { .. } => LaunchPreflightDecision::LaunchInconclusive,
    }
}

pub(crate) fn cancel_unavailable_launch_state(
    unavailable_launch_warning: &mut Option<UnavailableLaunchWarning>,
    launch_preflight_account: &mut Option<AccountId>,
    launching_account: &mut Option<AccountId>,
    launch_progress_checking: &mut bool,
) {
    *unavailable_launch_warning = None;
    *launch_preflight_account = None;
    *launching_account = None;
    *launch_progress_checking = false;
}

/// The account's activity, and whether VALORANT is running on this PC.
async fn check_account_in_game(
    account: AccountProfile,
    client_version: String,
) -> (AccountActivityCheck, bool) {
    let account_id = account.id;
    let check = match riot::client::RiotApi::shared() {
        Ok(api) => fetch_account_availability(&api, account, client_version).await,
        Err(_) => AccountActivityCheck {
            account_id,
            availability: AccountAvailability::activity_check_failed(),
        },
    };

    (check, valorant_is_running().await)
}
