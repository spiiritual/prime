use std::path::PathBuf;

use ::accounts::storage::StoredState;
use ::login::session::ApiIdentity;
use ::login::{AccountId, AuthSession, LauncherSessionBackup};

pub(super) fn non_empty_path(input: &str) -> Option<PathBuf> {
    let trimmed = input.trim();

    if trimmed.is_empty() {
        None
    } else {
        Some(PathBuf::from(trimmed))
    }
}

/// The Riot Client path typed in Settings, without the quotes Windows' "Copy as path" adds.
pub(super) fn typed_riot_client_path(input: &str) -> Option<PathBuf> {
    let trimmed = input.trim();
    let unquoted = trimmed
        .strip_prefix('"')
        .and_then(|rest| rest.strip_suffix('"'))
        .unwrap_or(trimmed);

    non_empty_path(unquoted)
}

pub(super) fn format_bytes(bytes: u64) -> String {
    const KB: f64 = 1024.0;
    const MB: f64 = KB * 1024.0;
    const GB: f64 = MB * 1024.0;
    let bytes_f = bytes as f64;

    if bytes_f >= GB {
        format!("{:.1} GB", bytes_f / GB)
    } else if bytes_f >= MB {
        format!("{:.1} MB", bytes_f / MB)
    } else if bytes_f >= KB {
        format!("{:.1} KB", bytes_f / KB)
    } else {
        format!("{bytes} B")
    }
}

pub(super) fn cache_account_api_context(
    state: &mut StoredState,
    account_id: AccountId,
    session: AuthSession,
    launcher_session: Option<LauncherSessionBackup>,
    identity: ApiIdentity,
) -> Result<(), String> {
    let Some(account) = state
        .accounts
        .iter_mut()
        .find(|account| account.id == account_id)
    else {
        return Err("selected profile no longer exists".to_string());
    };

    // Check the identity first so a session for another Riot account changes nothing.
    account
        .check_puuid(&identity.puuid)
        .map_err(|error| error.to_string())?;

    account.shard = identity.shard;
    if identity.region.is_some() {
        account.region = identity.region;
    }
    account.session = Some(session);
    if let Some(launcher_session) = launcher_session {
        account.launcher_session = Some(launcher_session);
    }

    match (identity.game_name, identity.tag_line) {
        (Some(game_name), Some(tag_line)) => account
            .apply_riot_identity(identity.puuid, game_name, tag_line)
            .map_err(|error| error.to_string()),
        _ => {
            account.puuid = Some(identity.puuid);
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests;
