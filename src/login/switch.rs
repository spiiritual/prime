//! Switching Riot Client to a saved account and launching VALORANT.

use std::path::PathBuf;

use crate::launch::{
    VALORANT_OPEN_POLL_INTERVAL, VALORANT_OPEN_TIMEOUT, close_riot_processes, launch_valorant,
    wait_for_valorant_window,
};
use crate::login::files::{
    apply_launcher_session_backup, sync_current_launcher_session_backup,
    sync_signed_in_launcher_session,
};
use crate::login::{AccountId, LauncherSessionBackup};

pub async fn launch_account(
    riot_client_path: Option<PathBuf>,
    chat_proxy_port: Option<u16>,
    backup: Option<LauncherSessionBackup>,
    saved_sessions: Vec<(AccountId, LauncherSessionBackup)>,
) -> Result<LaunchAccountResult, String> {
    let backup = require_launcher_session(backup)?;

    let previous_sync = prepare_account_launch(
        riot_client_path,
        chat_proxy_port,
        backup.clone(),
        saved_sessions,
    )
    .await?;
    wait_for_valorant_window(VALORANT_OPEN_TIMEOUT, VALORANT_OPEN_POLL_INTERVAL).await?;
    let sync = sync_launcher_session_after_launch(backup).await;

    Ok(LaunchAccountResult {
        previous_account_backup: previous_sync.as_ref().ok().cloned().flatten(),
        previous_account_sync_warning: previous_sync.err(),
        synced_backup: sync.as_ref().ok().cloned(),
        sync_warning: sync.err(),
    })
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct LaunchAccountResult {
    /// The account that was signed in before switching, with its backup refreshed from the live login.
    pub previous_account_backup: Option<(AccountId, LauncherSessionBackup)>,
    pub previous_account_sync_warning: Option<String>,
    pub synced_backup: Option<LauncherSessionBackup>,
    pub sync_warning: Option<String>,
}

/// The account that was signed in before a switch, with its backup refreshed from the live login,
/// or why that login could not be saved.
pub type PreviousAccountSync = Result<Option<(AccountId, LauncherSessionBackup)>, String>;

async fn prepare_account_launch(
    riot_client_path: Option<PathBuf>,
    chat_proxy_port: Option<u16>,
    backup: LauncherSessionBackup,
    saved_sessions: Vec<(AccountId, LauncherSessionBackup)>,
) -> Result<PreviousAccountSync, String> {
    tokio::task::spawn_blocking(move || {
        close_riot_processes().map_err(|error| error.to_string())?;
        // Save the outgoing login first; Riot may have rotated its refresh token since capture.
        let previous_sync =
            sync_signed_in_launcher_session(&saved_sessions).map_err(|error| error.to_string());
        apply_launcher_session_backup(&backup).map_err(|error| error.to_string())?;
        launch_valorant(riot_client_path.as_deref(), chat_proxy_port)
            .map_err(|error| error.to_string())?;
        Ok(previous_sync)
    })
    .await
    .map_err(|error| format!("failed to join VALORANT launch preparation task: {error}"))?
}

async fn sync_launcher_session_after_launch(
    backup: LauncherSessionBackup,
) -> Result<LauncherSessionBackup, String> {
    tokio::task::spawn_blocking(move || sync_current_launcher_session_backup(&backup))
        .await
        .map_err(|error| format!("failed to join launcher session backup sync task: {error}"))?
        .map_err(|error| error.to_string())
}

pub fn require_launcher_session(
    backup: Option<LauncherSessionBackup>,
) -> Result<LauncherSessionBackup, String> {
    let Some(backup) = backup else {
        return Err(
            "selected account does not have a captured launcher session; start login capture first"
                .to_string(),
        );
    };

    if !backup.is_ready() {
        return Err(
            "selected account launcher session is incomplete, missing Riot private settings, or its backup folder is missing; re-capture selected login"
                .to_string(),
        );
    }

    Ok(backup)
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::PathBuf;

    use tempfile::tempdir;

    use super::*;

    #[test]
    fn require_launcher_session_rejects_missing_backup() {
        let err = require_launcher_session(None).expect_err("missing backup");

        assert!(err.contains("captured launcher session"));
    }

    #[test]
    fn require_launcher_session_rejects_missing_backup_folder() {
        let err = require_launcher_session(Some(LauncherSessionBackup {
            data_dir: PathBuf::from("missing-launcher-backup"),
            captured_at_unix: 100,
            puuid: "puuid".to_string(),
            unknown: Default::default(),
        }))
        .expect_err("missing backup folder");

        assert!(err.contains("backup folder is missing"));
    }

    #[test]
    fn require_launcher_session_rejects_missing_private_settings_file() {
        let dir = tempdir().expect("temp dir");
        let err = require_launcher_session(Some(LauncherSessionBackup {
            data_dir: dir.path().to_path_buf(),
            captured_at_unix: 100,
            puuid: "puuid".to_string(),
            unknown: Default::default(),
        }))
        .expect_err("missing private settings");

        assert!(err.contains("missing Riot private settings"));
    }

    #[test]
    fn require_launcher_session_accepts_ready_backup() {
        let dir = tempdir().expect("temp dir");
        fs::write(dir.path().join("RiotGamesPrivateSettings.yaml"), "settings")
            .expect("private settings");
        let backup = LauncherSessionBackup {
            data_dir: dir.path().to_path_buf(),
            captured_at_unix: 100,
            puuid: "puuid".to_string(),
            unknown: Default::default(),
        };

        let accepted = require_launcher_session(Some(backup)).expect("ready backup");

        assert_eq!(accepted.puuid, "puuid");
    }
}
