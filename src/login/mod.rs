//! Adding, re-capturing, importing and exporting accounts.

pub(crate) mod capture;
pub(crate) mod dialogs;
pub(crate) mod transfer;

use iced::Task;

use ::accounts::transfer::ImportedAccount;
use ::login::capture::CapturedAccountDraft;
use ::login::files::CapturedLauncherSession;
use ::login::switch::PreviousAccountSync;
use ::login::{AccountId, LauncherSessionBackup};

use crate::{Message, PrimeApp};
use capture::{LauncherCaptureKind, LoginCapture, LoginCaptureTarget};
use transfer::AccountExportOutput;

/// What the add, re-capture, import and export dialogs hold.
#[derive(Clone, Debug, Default)]
pub(crate) struct LoginUi {
    pub(crate) new_display_name: String,
    pub(crate) redirect_input: String,
    pub(crate) show_add_account_prompt: bool,
    pub(crate) show_import_account_prompt: bool,
    pub(crate) import_account_input: String,
    pub(crate) import_account_in_progress: bool,
    pub(crate) exported_account: Option<AccountExportOutput>,
    pub(crate) account_export_in_progress: bool,
    pub(crate) confirm_recapture_account: Option<AccountId>,
    /// Set while the add or re-capture prompt is open and VALORANT was found running, since
    /// continuing closes the game.
    pub(crate) capture_prompt_valorant_running: bool,
    pub(crate) pending_account: Option<CapturedAccountDraft>,
    /// Whether a newly added account's VALORANT settings are saved as a settings profile.
    pub(crate) save_settings_on_add: bool,
    pub(crate) launcher_capture_in_progress: bool,
    pub(crate) launcher_capture_kind: Option<LauncherCaptureKind>,
    /// The running add or re-capture that reopened Riot Client for a sign-in.
    pub(crate) login_capture: Option<LoginCapture>,
}

/// An imported account is much bigger than any other payload, and one message is in flight at a
/// time, so it stays unboxed as it was among the app's own messages.
#[allow(clippy::large_enum_variant)]
#[derive(Clone, Debug)]
pub(crate) enum LoginMessage {
    NewDisplayNameChanged(String),
    SaveSettingsOnAddToggled(bool),
    AddAccount,
    AddCurrentAccount,
    ConfirmAddAccountCapture,
    CancelAddAccountCapture,
    /// Riot Client was closed, the signed-in account's login saved, and Riot Client reopened for a
    /// sign-in. The outer error means Riot Client could not be reopened; the inner one that the
    /// previous login could not be saved.
    LoginCapturePrepared {
        target: LoginCaptureTarget,
        result: Result<PreviousAccountSync, String>,
    },
    CancelLoginCapture,
    /// Whether VALORANT was running when the add or re-capture prompt opened.
    CapturePromptGameChecked(bool),
    AccountCaptureFinished(Result<CapturedAccountDraft, String>),
    CurrentAccountCaptureFinished(Result<CapturedAccountDraft, String>),
    ConfirmCapturedAccount,
    CancelCapturedAccount,
    RequestExportAccount(AccountId),
    AccountExportPrepared(Result<AccountExportOutput, String>),
    CopyAccountExport,
    AccountExportCopied(String, Result<(), String>),
    CloseAccountExport,
    OpenImportAccount,
    ImportAccountInputChanged(String),
    CancelImportAccount,
    ConfirmImportAccount,
    AccountImported(Result<ImportedAccount, String>),
    RedirectChanged(String),
    ImportRedirect,
    RequestLauncherSessionLogin(AccountId),
    CancelLauncherSessionLogin,
    StartLauncherSessionLogin(AccountId),
    /// Re-capture for the given account finished; the capture is staged in its own slot.
    LauncherSessionLoginStarted(AccountId, Result<CapturedLauncherSession, String>),
    LoginCaptureSignInTick,
    LoginCaptureSignInChecked(bool),
}

impl PrimeApp {
    pub(crate) fn update_login(&mut self, message: LoginMessage) -> Task<Message> {
        match message {
            LoginMessage::NewDisplayNameChanged(value) => self.new_display_name_changed(value),
            LoginMessage::SaveSettingsOnAddToggled(save) => self.save_settings_on_add_toggled(save),
            LoginMessage::AddAccount => self.add_account(),
            LoginMessage::AddCurrentAccount => self.add_current_account(),
            LoginMessage::ConfirmAddAccountCapture => self.confirm_add_account_capture(),
            LoginMessage::LoginCapturePrepared { target, result } => {
                self.handle_login_capture_prepared(target, result)
            }
            LoginMessage::CancelLoginCapture => self.cancel_login_capture(),
            LoginMessage::CapturePromptGameChecked(valorant_running) => {
                self.capture_prompt_game_checked(valorant_running)
            }
            LoginMessage::CancelAddAccountCapture => self.cancel_add_account_capture(),
            LoginMessage::AccountCaptureFinished(result) => self.account_capture_finished(result),
            LoginMessage::CurrentAccountCaptureFinished(result) => {
                self.current_account_capture_finished(result)
            }
            LoginMessage::ConfirmCapturedAccount => self.confirm_captured_account(),
            LoginMessage::CancelCapturedAccount => self.cancel_captured_account(),
            LoginMessage::RequestLauncherSessionLogin(account_id) => {
                self.request_launcher_session_login(account_id)
            }
            LoginMessage::CancelLauncherSessionLogin => self.cancel_launcher_session_login(),
            LoginMessage::StartLauncherSessionLogin(account_id) => {
                self.start_launcher_session_login(account_id)
            }
            LoginMessage::LauncherSessionLoginStarted(account_id, result) => {
                self.launcher_session_login_started(account_id, result)
            }
            LoginMessage::LoginCaptureSignInTick => self.login_capture_sign_in_tick(),
            LoginMessage::LoginCaptureSignInChecked(signed_in) => {
                self.login_capture_sign_in_checked(signed_in)
            }
            LoginMessage::RequestExportAccount(id) => self.request_export_account(id),
            LoginMessage::AccountExportPrepared(result) => self.account_export_prepared(result),
            LoginMessage::CopyAccountExport => self.copy_account_export(),
            LoginMessage::AccountExportCopied(display_name, result) => {
                self.account_export_copied(display_name, result)
            }
            LoginMessage::CloseAccountExport => self.close_account_export(),
            LoginMessage::OpenImportAccount => self.open_import_account(),
            LoginMessage::ImportAccountInputChanged(value) => {
                self.import_account_input_changed(value)
            }
            LoginMessage::CancelImportAccount => self.cancel_import_account(),
            LoginMessage::ConfirmImportAccount => self.confirm_import_account(),
            LoginMessage::AccountImported(result) => self.account_imported(result),
            LoginMessage::RedirectChanged(value) => self.redirect_changed(value),
            LoginMessage::ImportRedirect => self.import_redirect(),
        }
    }

    /// Records the refreshed backup of the account that was signed in before a switch. Returns
    /// whether anything changed and needs saving.
    pub(crate) fn store_previous_account_backup(
        &mut self,
        previous: Option<(AccountId, LauncherSessionBackup)>,
    ) -> bool {
        let Some((account_id, backup)) = previous else {
            return false;
        };
        let Some(account) = self
            .state
            .accounts
            .iter_mut()
            .find(|account| account.id == account_id)
        else {
            return false;
        };

        // Only accept it if the account still points at that slot; it may have been re-captured or
        // removed while the launch ran.
        if account
            .launcher_session
            .as_ref()
            .is_none_or(|current| current.data_dir != backup.data_dir)
        {
            return false;
        }

        account.launcher_session = Some(backup);
        true
    }

    /// Every saved account's launcher backup, so the account signed in to Riot Client can be
    /// found and its live login saved before switching away from it.
    pub(crate) fn saved_launcher_sessions(&self) -> Vec<(AccountId, LauncherSessionBackup)> {
        self.state
            .accounts
            .iter()
            .filter_map(|account| {
                account
                    .launcher_session
                    .clone()
                    .map(|backup| (account.id, backup))
            })
            .collect()
    }
}
