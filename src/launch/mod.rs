//! Launching VALORANT as a saved account, and the chat proxy launches go through.

use riot::chat_proxy::ChatProxy;

use ::login::AccountId;

use crate::{StatusLaunchFailure, UnavailableLaunchWarning};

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
