//! Switching Riot Client to a saved account and launching VALORANT.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use riot::launch::{
    check_valorant_window, close_riot_processes, launch_valorant, valorant_is_running,
};
use riot::local_client::{launch_readiness, start_valorant};

use crate::files::{
    apply_launcher_session_backup, sync_current_launcher_session_backup,
    sync_signed_in_launcher_session,
};
use crate::game_start::{GameStart, LaunchProgress, LaunchStage, Step};
use crate::{AccountId, LauncherSessionBackup};

const VALORANT_OPEN_TIMEOUT: Duration = Duration::from_secs(300);
const VALORANT_OPEN_POLL_INTERVAL: Duration = Duration::from_secs(1);

/// Restores `backup`'s login, opens Riot Client and gets VALORANT running, keeping `progress` on
/// what it's waiting for. Returns once VALORANT's window shows.
pub async fn launch_account(
    riot_client_path: Option<PathBuf>,
    chat_proxy_port: Option<u16>,
    backup: Option<LauncherSessionBackup>,
    saved_sessions: Vec<(AccountId, LauncherSessionBackup)>,
    progress: LaunchProgress,
) -> Result<LaunchAccountResult, String> {
    let backup = require_launcher_session(backup)?;

    let previous_sync = prepare_account_launch(
        riot_client_path,
        chat_proxy_port,
        backup.clone(),
        saved_sessions,
    )
    .await?;
    start_game(&backup, &progress).await?;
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

/// Waits for VALORANT's window, asking Riot Client for the game once it's ready.
async fn start_game(
    backup: &LauncherSessionBackup,
    progress: &LaunchProgress,
) -> Result<(), String> {
    let started = Instant::now();
    let mut waiting_since = started;
    let mut game = GameStart::new(&backup.puuid);

    while waiting_since.elapsed() < VALORANT_OPEN_TIMEOUT {
        if check_valorant_window().await? {
            return Ok(());
        }

        let riot_client = launch_readiness().await;
        let game_running = valorant_is_running().await;
        match game.next(riot_client.as_ref(), game_running, started.elapsed()) {
            Step::Wait(stage) => {
                // An update takes as long as it takes.
                if stage == LaunchStage::Updating {
                    waiting_since = Instant::now();
                }
                progress.set(stage);
            }
            Step::Ask => {
                progress.set(LaunchStage::Starting);
                // Riot Client replaces the login as it signs in, so save the new one now: a
                // launch that stalls from here on would leave the old one. The save once the
                // window shows reports any failure.
                let _ = sync_launcher_session_after_launch(backup.clone()).await;
                game.answered(start_valorant().await.is_ok(), started.elapsed());
            }
        }

        tokio::time::sleep(VALORANT_OPEN_POLL_INTERVAL).await;
    }

    Err(match progress.stage() {
        LaunchStage::NeedsSignIn => {
            "Riot Client didn't sign in to this account. Sign in there, or re-capture its login"
        }
        _ => "VALORANT didn't open. Press Play in Riot Client, or launch again",
    }
    .to_string())
}

async fn sync_launcher_session_after_launch(
    backup: LauncherSessionBackup,
) -> Result<LauncherSessionBackup, String> {
    tokio::task::spawn_blocking(move || sync_current_launcher_session_backup(&backup))
        .await
        .map_err(|error| format!("failed to join launcher session backup sync task: {error}"))?
        .map_err(|error| error.to_string())
}

fn require_launcher_session(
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
