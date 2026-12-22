//! Adding, re-capturing, importing and exporting accounts.

use ::login::AccountId;
use ::login::capture::CapturedAccountDraft;

use crate::{AccountExportOutput, LauncherCaptureKind, LoginCapture};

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
