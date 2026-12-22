use std::path::PathBuf;
use std::time::Duration;

use crate::launch::{close_riot_client_processes, close_riot_processes, launch_riot_login_capture};
use crate::login::files::{
    CapturedLauncherSession, LauncherSessionError, capture_current_launcher_session,
    clear_existing_launcher_data_dirs, remove_launcher_session_backup,
    sync_signed_in_launcher_session,
};
use crate::login::requests;
use crate::login::session::{reauth_launcher_backup, resolve_session_shard};
use crate::login::switch::PreviousAccountSync;
use crate::login::{AccountId, AuthSession, LauncherSessionBackup};
use crate::riot::client::RiotApi;
use crate::riot::region::Shard;

pub const LOGIN_CAPTURE_TIMEOUT: Duration = Duration::from_secs(600);
pub const LOGIN_CAPTURE_POLL_INTERVAL: Duration = Duration::from_secs(2);

/// Closes VALORANT and Riot Client, saves the signed-in account's live login to its backup, clears
/// the live login and reopens Riot Client for a sign-in. Riot may have rotated the signed-in
/// account's refresh token since its last sync, so it is saved before the live login is cleared.
pub async fn prepare_login_capture(
    riot_client_path: Option<PathBuf>,
    saved_sessions: Vec<(AccountId, LauncherSessionBackup)>,
) -> Result<PreviousAccountSync, String> {
    tokio::task::spawn_blocking(move || {
        close_riot_processes().map_err(|error| error.to_string())?;
        let previous_sync =
            sync_signed_in_launcher_session(&saved_sessions).map_err(|error| error.to_string());
        clear_existing_launcher_data_dirs().map_err(|error| error.to_string())?;
        launch_riot_login_capture(riot_client_path.as_deref())
            .map_err(|error| error.to_string())?;
        Ok(previous_sync)
    })
    .await
    .map_err(|error| format!("failed to join login capture preparation task: {error}"))?
}

async fn wait_for_login_capture(
    account_id: AccountId,
    backup_root: PathBuf,
) -> Result<CapturedLauncherSession, String> {
    wait_for_launcher_session_capture(
        account_id,
        backup_root,
        LOGIN_CAPTURE_TIMEOUT,
        LOGIN_CAPTURE_POLL_INTERVAL,
    )
    .await
}

/// Waits for the re-capture sign-in after `prepare_login_capture` and resolves whose login it is.
pub async fn finish_verified_launcher_session_login(
    account_id: AccountId,
    backup_root: PathBuf,
) -> Result<CapturedLauncherSession, String> {
    let mut captured = wait_for_login_capture(account_id, backup_root.clone()).await?;
    match resolve_captured_launcher_identity(&captured.backup, Shard::default()).await {
        Ok(identity) => {
            captured.backup.puuid = identity.puuid;
            Ok(captured)
        }
        Err(error) => {
            let _ = remove_launcher_session_backup(backup_root, account_id);
            Err(format!(
                "captured remembered login, but Prime could not resolve the account identity: {error}. Try again, or import a fresh redirect token from Settings."
            ))
        }
    }
}

pub async fn wait_for_launcher_session_capture(
    account_id: AccountId,
    backup_root: PathBuf,
    timeout: Duration,
    poll_interval: Duration,
) -> Result<CapturedLauncherSession, String> {
    let started = std::time::Instant::now();

    while started.elapsed() < timeout {
        match capture_current_launcher_session(account_id, &backup_root) {
            Ok(captured) => return Ok(captured),
            Err(error) if is_pending_launcher_capture_error(&error) => {
                tokio::time::sleep(poll_interval).await;
            }
            Err(error) => return Err(error.to_string()),
        }
    }

    Err(
        "timed out waiting for the Riot Client login; sign in with \u{201c}Stay signed in\u{201d} ticked"
            .to_string(),
    )
}

/// Riot Client has kept no login yet. Signing in without "Stay signed in" leaves either no
/// settings file or one without a refresh token, and both wait for the user to sign in again.
pub fn is_pending_launcher_capture_error(error: &LauncherSessionError) -> bool {
    matches!(
        error,
        LauncherSessionError::PrivateSettingsNotFound | LauncherSessionError::MissingRefreshToken
    )
}

/// Waits for the new account's sign-in after `prepare_login_capture`, then closes Riot Client and
/// resolves the account's identity.
pub async fn finish_account_capture(
    account_id: AccountId,
    backup_root: PathBuf,
) -> Result<CapturedAccountDraft, String> {
    let captured = wait_for_login_capture(account_id, backup_root.clone()).await?;
    if let Err(error) = close_riot_client_after_capture().await {
        let _ = remove_launcher_session_backup(backup_root, account_id);
        return Err(error);
    }

    match enrich_captured_account(captured).await {
        Ok(draft) => Ok(draft),
        Err(error) => {
            let _ = remove_launcher_session_backup(backup_root, account_id);
            Err(error)
        }
    }
}

pub async fn start_current_account_capture(
    account_id: AccountId,
    backup_root: PathBuf,
) -> Result<CapturedAccountDraft, String> {
    let backup_root_for_capture = backup_root.clone();
    let captured = tokio::task::spawn_blocking(move || {
        capture_current_launcher_session(account_id, &backup_root_for_capture)
    })
    .await
    .map_err(|error| format!("failed to join current launcher session capture task: {error}"))?
    .map_err(current_account_capture_error)?;

    match enrich_captured_account(captured).await {
        Ok(draft) => Ok(draft),
        Err(error) => {
            let _ = remove_launcher_session_backup(backup_root, account_id);
            Err(error)
        }
    }
}

fn current_account_capture_error(error: LauncherSessionError) -> String {
    match error {
        LauncherSessionError::PrivateSettingsNotFound
        | LauncherSessionError::MissingRefreshToken => {
            "Riot Client is not signed in with \u{201c}Stay signed in\u{201d} ticked".to_string()
        }
        error => error.to_string(),
    }
}

async fn close_riot_client_after_capture() -> Result<(), String> {
    tokio::task::spawn_blocking(close_riot_client_processes)
        .await
        .map_err(|error| format!("failed to join Riot Client close task: {error}"))?
        .map_err(|error| error.to_string())
}

pub async fn enrich_captured_account(
    captured: CapturedLauncherSession,
) -> Result<CapturedAccountDraft, String> {
    let mut draft = CapturedAccountDraft::new(captured.account_id, captured.backup);
    enrich_captured_account_identity(&mut draft)
        .await
        .map_err(|error| {
            format!(
                "captured remembered login, but Prime could not resolve the account identity: {error}. Try again, or import a fresh redirect token from Settings."
            )
        })?;
    Ok(draft)
}

pub async fn enrich_captured_account_identity(
    draft: &mut CapturedAccountDraft,
) -> Result<(), String> {
    let identity = resolve_captured_launcher_identity(&draft.backup, draft.shard).await?;

    draft.puuid = identity.puuid.clone();
    draft.backup.puuid = identity.puuid;
    draft.game_name = Some(identity.game_name);
    draft.tag_line = Some(identity.tag_line);
    draft.shard = identity.shard;
    draft.session = Some(identity.session);
    Ok(())
}

async fn resolve_captured_launcher_identity(
    backup: &LauncherSessionBackup,
    fallback_shard: Shard,
) -> Result<CapturedLauncherIdentity, String> {
    let api = RiotApi::shared().map_err(|error| error.to_string())?;
    let mut session = reauth_launcher_backup(&api, backup).await?.session;
    let player_info = requests::player_info(&api, &session.access_token)
        .await
        .map_err(|error| error.to_string())?;
    let puuid = player_info.sub.trim().to_string();

    if puuid.is_empty() {
        return Err("Riot player info did not include a PUUID".to_string());
    }

    let shard = resolve_session_shard(&api, &session, Some(&player_info), fallback_shard).await;

    if session
        .entitlements_token
        .as_ref()
        .is_none_or(|token| token.trim().is_empty())
        && let Ok(entitlement) = requests::entitlement(&api, &session.access_token).await
    {
        session.entitlements_token = Some(entitlement.entitlements_token);
    }

    Ok(CapturedLauncherIdentity {
        session,
        puuid,
        game_name: player_info.acct.game_name,
        tag_line: player_info.acct.tag_line,
        shard,
    })
}

struct CapturedLauncherIdentity {
    session: AuthSession,
    puuid: String,
    game_name: String,
    tag_line: String,
    shard: Shard,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CapturedAccountDraft {
    pub account_id: AccountId,
    pub backup: LauncherSessionBackup,
    pub puuid: String,
    pub game_name: Option<String>,
    pub tag_line: Option<String>,
    pub shard: Shard,
    pub session: Option<AuthSession>,
}

impl CapturedAccountDraft {
    pub fn new(account_id: AccountId, backup: LauncherSessionBackup) -> Self {
        let puuid = backup.puuid.clone();

        Self {
            account_id,
            backup,
            puuid,
            game_name: None,
            tag_line: None,
            shard: Shard::default(),
            session: None,
        }
    }

    pub fn riot_id(&self) -> Option<String> {
        match (&self.game_name, &self.tag_line) {
            (Some(game_name), Some(tag_line)) if !game_name.is_empty() && !tag_line.is_empty() => {
                Some(format!("{game_name}#{tag_line}"))
            }
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use crate::login::files::LauncherSessionError;

    #[test]
    fn a_login_capture_waits_while_riot_client_kept_no_login() {
        assert!(is_pending_launcher_capture_error(
            &LauncherSessionError::PrivateSettingsNotFound
        ));
        assert!(is_pending_launcher_capture_error(
            &LauncherSessionError::MissingRefreshToken
        ));
        assert!(!is_pending_launcher_capture_error(
            &LauncherSessionError::DifferentAccountSignedIn
        ));
    }
}
