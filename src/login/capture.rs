//! Adding and re-capturing accounts: the captures, their messages and the account they save.

use iced::{Task, window};
use riot::launch::valorant_is_running;

use ::accounts::profile::AccountProfile;
use ::login::AccountId;
use ::login::capture::{
    CapturedAccountDraft, finish_account_capture, finish_verified_launcher_session_login,
    prepare_login_capture, start_current_account_capture,
};
use ::login::files::{
    CapturedLauncherSession, adopt_launcher_session_backup, remove_launcher_session_backup,
};
use ::login::switch::PreviousAccountSync;

use crate::app::default_preset_name;
use crate::login::LoginMessage;
use crate::{Message, PrimeApp, Status};

/// Signed in for this many checks in a row with no remembered login yet means "Stay signed in"
/// wasn't ticked: the capture itself looks every 2 seconds, so a remembered login would be found.
pub(crate) const LOGIN_CAPTURE_UNTICKED_CHECKS: u8 = 3;

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) enum LauncherCaptureKind {
    New,
    Current,
    Existing,
}

/// A login capture that closes Riot Client, clears its live login and waits for a new sign-in.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum LoginCaptureTarget {
    /// Adding an account; the login is captured into the new account's slot.
    NewAccount(AccountId),
    /// Re-capturing an account; the login is staged in its own slot until it is verified.
    Existing {
        account_id: AccountId,
        staging_id: AccountId,
    },
}

impl LoginCaptureTarget {
    pub(crate) fn kind(self) -> LauncherCaptureKind {
        match self {
            Self::NewAccount(_) => LauncherCaptureKind::New,
            Self::Existing { .. } => LauncherCaptureKind::Existing,
        }
    }

    /// The backup slot the captured login is copied into.
    fn slot_id(self) -> AccountId {
        match self {
            Self::NewAccount(account_id) => account_id,
            Self::Existing { staging_id, .. } => staging_id,
        }
    }
}

#[derive(Clone, Debug)]
pub(crate) struct LoginCapture {
    pub(crate) target: LoginCaptureTarget,
    /// Set once Riot Client is open and the wait for a sign-in has started; only then can the
    /// capture be cancelled.
    pub(crate) wait: Option<iced::task::Handle>,
    /// How many checks in a row found Riot Client signed in while the capture kept waiting.
    pub(crate) signed_in_checks: u8,
}

impl LoginCapture {
    pub(crate) fn new(target: LoginCaptureTarget) -> Self {
        Self {
            target,
            wait: None,
            signed_in_checks: 0,
        }
    }

    /// Riot Client is signed in but kept no login, so "Stay signed in" wasn't ticked.
    pub(crate) fn unticked(&self) -> bool {
        self.signed_in_checks >= LOGIN_CAPTURE_UNTICKED_CHECKS
    }
}

impl PrimeApp {
    /// Debug builds only: `PRIME_PREVIEW_LOGIN_CAPTURE=1` opens the add-account dialog at its first
    /// step and `=2` at its second, with nothing running, so its look can be checked without
    /// touching Riot Client.
    #[cfg(debug_assertions)]
    pub(crate) fn preview_login_capture(&mut self) {
        let wait = match std::env::var("PRIME_PREVIEW_LOGIN_CAPTURE").as_deref() {
            Ok("1") => None,
            // Nothing runs behind the handle, so Cancel only closes the dialog.
            Ok("2") => Some(Task::<Message>::none().abortable().1),
            _ => return,
        };
        let target = LoginCaptureTarget::NewAccount(AccountId::new());
        self.login.launcher_capture_in_progress = true;
        self.login.launcher_capture_kind = Some(target.kind());
        self.login.login_capture = Some(LoginCapture {
            wait,
            ..LoginCapture::new(target)
        });
    }

    pub(super) fn new_display_name_changed(&mut self, value: String) -> Task<Message> {
        self.login.new_display_name = value;
        Task::none()
    }

    pub(super) fn save_settings_on_add_toggled(&mut self, save: bool) -> Task<Message> {
        self.login.save_settings_on_add = save;
        Task::none()
    }

    pub(super) fn add_account(&mut self) -> Task<Message> {
        if self.login_capture_blocked() {
            return Task::none();
        }

        self.close_account_surfaces();
        self.login.show_add_account_prompt = true;

        check_capture_prompt_game_task()
    }

    pub(super) fn add_current_account(&mut self) -> Task<Message> {
        if self.login_capture_blocked() {
            return Task::none();
        }

        let account_id = AccountId::new();
        let backup_root = self.repo.launcher_backups_dir();
        let discarded = self.discard_pending_account();
        self.close_account_surfaces();
        self.login.new_display_name.clear();
        self.set_status(Status::progress(if discarded {
            "Discarded the unsaved captured account; capturing the Riot account currently signed in"
        } else {
            "Capturing the Riot account currently signed in"
        }));
        self.login.launcher_capture_in_progress = true;
        self.login.launcher_capture_kind = Some(LauncherCaptureKind::Current);

        Task::perform(
            async move { start_current_account_capture(account_id, backup_root).await },
            |value| Message::Login(LoginMessage::CurrentAccountCaptureFinished(value)),
        )
    }

    pub(super) fn confirm_add_account_capture(&mut self) -> Task<Message> {
        if self.login_capture_blocked() {
            return Task::none();
        }

        // The sign-in dialog shows what's happening, so the only toast is for a loss.
        let discarded = self.discard_pending_account();
        if discarded {
            self.set_status(Status::warning("Discarded the unsaved captured account"));
        }
        self.close_account_surfaces();
        self.login.new_display_name.clear();
        self.start_login_capture(LoginCaptureTarget::NewAccount(AccountId::new()))
    }

    pub(super) fn capture_prompt_game_checked(&mut self, valorant_running: bool) -> Task<Message> {
        self.login.capture_prompt_valorant_running = valorant_running
            && (self.login.show_add_account_prompt
                || self.login.confirm_recapture_account.is_some());
        Task::none()
    }

    pub(super) fn cancel_add_account_capture(&mut self) -> Task<Message> {
        self.login.show_add_account_prompt = false;
        self.login.capture_prompt_valorant_running = false;
        Task::none()
    }

    pub(super) fn account_capture_finished(
        &mut self,
        result: Result<CapturedAccountDraft, String>,
    ) -> Task<Message> {
        let slot = result.as_ref().ok().map(|draft| draft.account_id);
        if !self.finish_login_capture(slot) {
            return Task::none();
        }

        match result {
            Ok(draft) => {
                self.login.new_display_name = draft
                    .game_name
                    .clone()
                    .unwrap_or_else(|| "New account".to_string());
                // The confirm dialog opens, so the capture's progress toast ends.
                self.clear_progress_status();
                self.login.pending_account = Some(draft);
                Task::batch([
                    self.show_accounts_tab_top(),
                    alert_and_focus_latest_window(),
                ])
            }
            Err(error) => {
                self.set_status(Status::error(format!("Could not add account: {error}")));
                Task::none()
            }
        }
    }

    pub(super) fn current_account_capture_finished(
        &mut self,
        result: Result<CapturedAccountDraft, String>,
    ) -> Task<Message> {
        self.login.launcher_capture_in_progress = false;
        self.login.launcher_capture_kind = None;

        match result {
            Ok(draft) => {
                if let Some(existing_id) = self
                    .state
                    .accounts
                    .iter()
                    .find(|account| {
                        account
                            .puuid
                            .as_ref()
                            .is_some_and(|puuid| puuid.eq_ignore_ascii_case(&draft.puuid))
                    })
                    .map(|account| account.id)
                {
                    return Task::batch([
                        self.update_existing_captured_account(existing_id, draft),
                        alert_and_focus_latest_window(),
                    ]);
                }

                self.login.new_display_name = draft
                    .game_name
                    .clone()
                    .unwrap_or_else(|| "New account".to_string());
                self.clear_progress_status();
                self.login.pending_account = Some(draft);
                Task::batch([
                    self.show_accounts_tab_top(),
                    alert_and_focus_latest_window(),
                ])
            }
            Err(error) => {
                self.set_status(Status::error(format!(
                    "Could not add current account: {error}"
                )));
                Task::none()
            }
        }
    }

    pub(super) fn cancel_captured_account(&mut self) -> Task<Message> {
        let Some(draft) = self.login.pending_account.as_ref() else {
            self.set_status(Status::error(
                "No captured account is waiting to be discarded",
            ));
            return Task::none();
        };

        if let Err(error) =
            remove_launcher_session_backup(self.repo.launcher_backups_dir(), draft.account_id)
        {
            self.set_status(Status::error(format!(
                "Could not discard captured account session: {error}"
            )));
            return Task::none();
        }

        self.login.pending_account = None;
        self.close_account_surfaces();
        self.login.new_display_name.clear();
        Task::none()
    }

    pub(super) fn request_launcher_session_login(
        &mut self,
        account_id: AccountId,
    ) -> Task<Message> {
        if self.login_capture_blocked() {
            return Task::none();
        }

        self.close_account_surfaces();

        if self
            .state
            .accounts
            .iter()
            .any(|account| account.id == account_id)
        {
            self.login.confirm_recapture_account = Some(account_id);
            check_capture_prompt_game_task()
        } else {
            self.set_status(Status::error("Account profile no longer exists"));
            Task::none()
        }
    }

    pub(super) fn cancel_launcher_session_login(&mut self) -> Task<Message> {
        self.login.confirm_recapture_account = None;
        self.login.capture_prompt_valorant_running = false;
        Task::none()
    }

    pub(super) fn start_launcher_session_login(&mut self, account_id: AccountId) -> Task<Message> {
        self.login.confirm_recapture_account = None;
        self.login.capture_prompt_valorant_running = false;

        if self.login_capture_blocked() {
            return Task::none();
        }

        if !self
            .state
            .accounts
            .iter()
            .any(|account| account.id == account_id)
        {
            self.open_account_menu = None;
            self.account_switcher_open = false;
            self.set_status(Status::error("Account profile no longer exists"));
            return Task::none();
        }

        // The sign-in dialog shows what's happening, so no toast.
        self.close_account_surfaces();
        // Capture into a separate slot so the account's working backup is only replaced
        // after the login is confirmed to belong to this account.
        self.start_login_capture(LoginCaptureTarget::Existing {
            account_id,
            staging_id: AccountId::new(),
        })
    }

    pub(super) fn launcher_session_login_started(
        &mut self,
        account_id: AccountId,
        result: Result<CapturedLauncherSession, String>,
    ) -> Task<Message> {
        let slot = result.as_ref().ok().map(|captured| captured.account_id);
        if !self.finish_login_capture(slot) {
            return Task::none();
        }

        // The user is signing in to Riot Client, so bring Prime back with the result.
        let stored = match result {
            Ok(captured) => self.store_captured_launcher_session(account_id, captured),
            Err(error) => {
                self.set_status(Status::error(format!(
                    "Could not complete launcher session login: {error}"
                )));
                Task::none()
            }
        };

        Task::batch([stored, alert_and_focus_latest_window()])
    }

    pub(super) fn login_capture_sign_in_tick(&mut self) -> Task<Message> {
        if self
            .login
            .login_capture
            .as_ref()
            .is_none_or(|capture| capture.wait.is_none())
        {
            return Task::none();
        }
        Task::perform(::login::riot_client::riot_client_signed_in(), |value| {
            Message::Login(LoginMessage::LoginCaptureSignInChecked(value))
        })
    }

    pub(super) fn login_capture_sign_in_checked(&mut self, signed_in: bool) -> Task<Message> {
        if let Some(capture) = &mut self.login.login_capture {
            capture.signed_in_checks = if signed_in {
                capture.signed_in_checks.saturating_add(1)
            } else {
                0
            };
        }
        Task::none()
    }

    fn start_login_capture(&mut self, target: LoginCaptureTarget) -> Task<Message> {
        let riot_client_path = self.state.riot_client_path.clone();
        let saved_sessions = self.saved_launcher_sessions();
        self.login.launcher_capture_in_progress = true;
        self.login.launcher_capture_kind = Some(target.kind());
        self.login.login_capture = Some(LoginCapture::new(target));

        Task::perform(
            prepare_login_capture(riot_client_path, saved_sessions),
            move |result| Message::Login(LoginMessage::LoginCapturePrepared { target, result }),
        )
    }

    pub(super) fn handle_login_capture_prepared(
        &mut self,
        target: LoginCaptureTarget,
        result: Result<PreviousAccountSync, String>,
    ) -> Task<Message> {
        let save = match &result {
            Ok(Ok(previous)) if self.store_previous_account_backup(previous.clone()) => {
                self.save_task()
            }
            _ => Task::none(),
        };

        if self
            .login
            .login_capture
            .as_ref()
            .map(|capture| capture.target)
            != Some(target)
        {
            return save;
        }

        let previous_sync_warning = match result {
            Ok(previous_sync) => previous_sync.err(),
            Err(error) => {
                self.end_login_capture();
                self.set_status(match target {
                    LoginCaptureTarget::NewAccount(_) => {
                        Status::error(format!("Could not add account: {error}"))
                    }
                    LoginCaptureTarget::Existing { .. } => Status::error(format!(
                        "Could not complete launcher session login: {error}"
                    )),
                });
                return save;
            }
        };

        if let Some(warning) = previous_sync_warning {
            self.set_status(Status::error(format!(
                "Could not save the previously signed-in account's login: {warning}. Sign in to Riot Client with \u{201c}Stay signed in\u{201d} ticked to continue."
            )));
        }

        let backup_root = self.repo.launcher_backups_dir();
        let (wait, handle) = match target {
            LoginCaptureTarget::NewAccount(account_id) => {
                Task::perform(finish_account_capture(account_id, backup_root), |value| {
                    Message::Login(LoginMessage::AccountCaptureFinished(value))
                })
            }
            LoginCaptureTarget::Existing {
                account_id,
                staging_id,
            } => Task::perform(
                finish_verified_launcher_session_login(staging_id, backup_root),
                move |result| {
                    Message::Login(LoginMessage::LauncherSessionLoginStarted(
                        account_id, result,
                    ))
                },
            ),
        }
        .abortable();

        if let Some(capture) = &mut self.login.login_capture {
            capture.wait = Some(handle);
        }

        Task::batch([save, wait])
    }

    pub(super) fn cancel_login_capture(&mut self) -> Task<Message> {
        // Until the wait starts, Riot Client is still being closed and reopened, and cancelling
        // would race that work.
        let Some(handle) = self
            .login
            .login_capture
            .as_ref()
            .and_then(|capture| capture.wait.clone())
        else {
            return Task::none();
        };
        let Some(capture) = self.login.login_capture.take() else {
            return Task::none();
        };

        handle.abort();
        self.end_login_capture();
        // The slot may already hold the new sign-in, which is a live login.
        self.set_status(
            match remove_launcher_session_backup(
                self.repo.launcher_backups_dir(),
                capture.target.slot_id(),
            ) {
                Ok(()) => Status::info("Canceled login capture. Riot Client was left open and signed out; launching an account from Prime signs it back in."),
                Err(error) => Status::error(format!(
                    "Canceled login capture, but could not remove its partial login backup: {error}"
                )),
            },
        );
        Task::none()
    }

    /// Ends the running add or re-capture when its result arrives. Returns false for a result
    /// from a capture that was cancelled, removing any login it copied.
    fn finish_login_capture(&mut self, slot: Option<AccountId>) -> bool {
        let current_slot = self
            .login
            .login_capture
            .as_ref()
            .map(|capture| capture.target.slot_id());

        if current_slot.is_none() || slot.is_some_and(|slot| Some(slot) != current_slot) {
            if let Some(slot) = slot {
                let _ = remove_launcher_session_backup(self.repo.launcher_backups_dir(), slot);
            }
            return false;
        }

        self.end_login_capture();
        true
    }

    fn end_login_capture(&mut self) {
        self.login.launcher_capture_in_progress = false;
        self.login.launcher_capture_kind = None;
        self.login.login_capture = None;
    }

    /// Drops an unsaved captured account and its backup folder, which holds a live login.
    /// Returns whether there was one.
    fn discard_pending_account(&mut self) -> bool {
        let Some(draft) = self.login.pending_account.take() else {
            return false;
        };

        let _ = remove_launcher_session_backup(self.repo.launcher_backups_dir(), draft.account_id);
        true
    }

    /// Login capture and launching both rewrite Riot Client's live login data, so only one may run.
    /// Returns true (and explains why in the status) when a capture cannot start right now.
    fn login_capture_blocked(&mut self) -> bool {
        if self.update_blocks_new_work() {
            return true;
        }

        if self.login.launcher_capture_in_progress {
            self.set_status(Status::error(
                "Launcher login capture is already in progress",
            ));
            return true;
        }

        if self.launch_in_progress() {
            self.set_status(Status::error(
                "Wait for VALORANT to finish launching before capturing a login",
            ));
            return true;
        }

        false
    }

    pub(super) fn confirm_captured_account(&mut self) -> Task<Message> {
        let Some(draft) = self.login.pending_account.clone() else {
            self.set_status(Status::error("No captured account is waiting to be saved"));
            return Task::none();
        };

        if let Some(existing_id) = self
            .state
            .accounts
            .iter()
            .find(|account| {
                account
                    .puuid
                    .as_ref()
                    .is_some_and(|puuid| puuid.eq_ignore_ascii_case(&draft.puuid))
            })
            .map(|account| account.id)
        {
            return self.update_existing_captured_account(existing_id, draft);
        }

        match AccountProfile::new(self.login.new_display_name.clone(), draft.shard) {
            Ok(mut account) => {
                account.id = draft.account_id;
                account.session = draft.session;

                if let Err(error) = account.attach_launcher_session(draft.backup) {
                    self.set_status(Status::error(format!("Captured account rejected: {error}")));
                    return Task::none();
                }

                if let (Some(game_name), Some(tag_line)) = (draft.game_name, draft.tag_line)
                    && let Err(error) =
                        account.apply_riot_identity(draft.puuid, game_name, tag_line)
                {
                    self.set_status(Status::error(format!(
                        "Captured identity rejected: {error}"
                    )));
                    return Task::none();
                }

                let added = format!("Added {}", account.summary());
                self.set_status(Status::success(added.clone()));
                self.state.push_account(account);
                self.account_availability.remove(&draft.account_id);
                self.state.select_account(draft.account_id);
                self.clear_selected_account_views();
                self.login.pending_account = None;
                self.login.new_display_name.clear();
                let saved =
                    Task::batch([self.save_task(), self.load_account_tab(draft.account_id)]);
                // Only a new account; a duplicate updates the existing one and adds nothing.
                if self.login.save_settings_on_add {
                    return Task::batch([
                        saved,
                        self.save_added_account_settings(draft.account_id, &added),
                    ]);
                }
                return saved;
            }
            Err(error) => {
                self.set_status(Status::error(error.to_string()));
            }
        }

        Task::none()
    }

    /// Saves a just-added account's VALORANT settings as a profile, when that was asked for.
    fn save_added_account_settings(&mut self, account_id: AccountId, added: &str) -> Task<Message> {
        let name = self
            .state
            .accounts
            .iter()
            .find(|account| account.id == account_id)
            .map(|account| default_preset_name(&account.display_name))
            .unwrap_or_default();
        let task = self.handle_message(Message::SaveSettingsPreset { account_id, name });

        if self.settings_saving_account == Some(account_id) {
            self.set_status(Status::progress(format!(
                "{added}. Saving its VALORANT settings as a preset"
            )));
        } else {
            self.set_status(Status::error(format!(
                "{added}, but its VALORANT settings could not be saved while other settings work runs"
            )));
        }

        task
    }

    fn update_existing_captured_account(
        &mut self,
        account_id: AccountId,
        draft: ::login::capture::CapturedAccountDraft,
    ) -> Task<Message> {
        let backup = match adopt_launcher_session_backup(
            self.repo.launcher_backups_dir(),
            draft.account_id,
            account_id,
            draft.backup,
        ) {
            Ok(backup) => backup,
            Err(error) => {
                self.set_status(Status::error(format!("Captured account rejected: {error}")));
                return Task::none();
            }
        };

        let Some(account) = self
            .state
            .accounts
            .iter_mut()
            .find(|account| account.id == account_id)
        else {
            self.set_status(match remove_launcher_session_backup(
                self.repo.launcher_backups_dir(),
                draft.account_id,
            ) {
                Ok(()) => Status::error("Captured account, but the profile no longer exists"),
                Err(error) => Status::error(format!(
                    "Captured account, but the profile no longer exists and cleanup failed: {error}"
                )),
            });
            return Task::none();
        };

        account.shard = draft.shard;
        account.session = draft.session;

        if let Err(error) = account.attach_launcher_session(backup) {
            self.set_status(Status::error(format!("Captured account rejected: {error}")));
            return Task::none();
        }

        if let (Some(game_name), Some(tag_line)) = (draft.game_name, draft.tag_line)
            && let Err(error) = account.apply_riot_identity(draft.puuid, game_name, tag_line)
        {
            self.set_status(Status::error(format!(
                "Captured identity rejected: {error}"
            )));
            return Task::none();
        }

        let summary = account.summary();
        self.account_availability.remove(&account_id);
        self.state.select_account(account_id);
        self.login.pending_account = None;
        self.login.new_display_name.clear();
        self.clear_selected_account_views();
        self.set_status(Status::error(format!(
            "Duplicate account: Prime did not add a new profile because this Riot account is already in Prime; updated and selected {summary}"
        )));
        Task::batch([self.save_task(), self.load_account_tab(account_id)])
    }

    fn store_captured_launcher_session(
        &mut self,
        account_id: AccountId,
        captured: CapturedLauncherSession,
    ) -> Task<Message> {
        let backup_root = self.repo.launcher_backups_dir();

        if let Some(account) = self
            .state
            .accounts
            .iter_mut()
            .find(|account| account.id == account_id)
        {
            let captured_puuid = captured.backup.puuid.clone();
            let summary = account.summary();

            if account
                .puuid
                .as_ref()
                .is_some_and(|puuid| !puuid.eq_ignore_ascii_case(&captured_puuid))
            {
                let _ = remove_launcher_session_backup(&backup_root, captured.account_id);
                self.set_status(Status::error(format!(
                    "Signed in as a different Riot account; {summary} was not changed. Re-capture and sign in to {summary}."
                )));
                return Task::none();
            }

            let backup = match adopt_launcher_session_backup(
                &backup_root,
                captured.account_id,
                account_id,
                captured.backup,
            ) {
                Ok(backup) => backup,
                Err(error) => {
                    let _ = remove_launcher_session_backup(&backup_root, captured.account_id);
                    self.set_status(Status::error(format!(
                        "Could not save the captured login for {summary}: {error}"
                    )));
                    return Task::none();
                }
            };

            if let Err(error) = account.attach_launcher_session(backup) {
                self.set_status(Status::error(format!("Launcher session rejected: {error}")));
                return Task::none();
            }

            self.set_status(Status::success(format!(
                "Captured launcher session for {summary} ({captured_puuid})"
            )));
            return Task::batch([self.save_task(), self.load_account_tab(account_id)]);
        }

        self.set_status(match remove_launcher_session_backup(
            self.repo.launcher_backups_dir(),
            captured.account_id,
        ) {
            Ok(()) => Status::error("Captured launcher session, but the profile no longer exists"),
            Err(error) => Status::error(format!(
                "Captured launcher session, but the profile no longer exists and cleanup failed: {error}"
            )),
        });
        Task::none()
    }
}

fn check_capture_prompt_game_task() -> Task<Message> {
    Task::perform(valorant_is_running(), |value| {
        Message::Login(LoginMessage::CapturePromptGameChecked(value))
    })
}

fn alert_and_focus_latest_window() -> Task<Message> {
    window::latest().then(|id| {
        id.map_or_else(Task::none, |id| {
            Task::batch([
                window::request_user_attention(id, Some(window::UserAttention::Informational)),
                window::gain_focus(id),
            ])
        })
    })
}
