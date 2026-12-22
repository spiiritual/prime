//! Loading the saved accounts when Prime starts.

use crate::storage::{AccountRepository, StoredState};
use ::login::files::{remove_legacy_launcher_backups, remove_unreferenced_launcher_backups};

#[derive(Clone, Debug)]
pub struct LoadedAccounts {
    pub state: StoredState,
    /// Accounts whose launcher session was captured by an older Riot Client and was removed.
    pub removed_legacy_sessions: Vec<String>,
    pub legacy_cleanup_error: Option<String>,
}

/// Loads saved accounts and removes launcher sessions captured by older Riot Client versions,
/// which can no longer be restored or reauthenticated.
pub fn load_accounts(repo: &AccountRepository) -> Result<LoadedAccounts, String> {
    let mut state = repo.load().map_err(|error| error.to_string())?;
    let removed_slots = match remove_legacy_launcher_backups(repo.launcher_backups_dir()) {
        Ok(removed_slots) => removed_slots,
        Err(error) => {
            return Ok(LoadedAccounts {
                state,
                removed_legacy_sessions: Vec::new(),
                legacy_cleanup_error: Some(error.to_string()),
            });
        }
    };

    let mut removed_legacy_sessions = Vec::new();
    for account in &mut state.accounts {
        if account.launcher_session.as_ref().is_some_and(|backup| {
            removed_slots
                .iter()
                .any(|slot| backup.data_dir.starts_with(slot))
        }) {
            account.launcher_session = None;
            removed_legacy_sessions.push(account.summary());
        }
    }

    let mut legacy_cleanup_error = if removed_legacy_sessions.is_empty() {
        None
    } else {
        repo.save(&state).err().map(|error| error.to_string())
    };

    let referenced_data_dirs = state
        .accounts
        .iter()
        .filter_map(|account| account.launcher_session.as_ref())
        .map(|backup| backup.data_dir.clone())
        .collect::<Vec<_>>();
    if let Err(error) =
        remove_unreferenced_launcher_backups(repo.launcher_backups_dir(), &referenced_data_dirs)
    {
        legacy_cleanup_error.get_or_insert(error.to_string());
    }

    Ok(LoadedAccounts {
        state,
        removed_legacy_sessions,
        legacy_cleanup_error,
    })
}

/// Test fixture: an account with a captured launcher session holding `settings`, under
/// `backup_root`.
#[cfg(any(test, feature = "test-support"))]
pub fn account_with_backup(
    backup_root: &std::path::Path,
    name: &str,
    settings: &str,
) -> crate::profile::AccountProfile {
    let mut account =
        crate::profile::AccountProfile::new(name, riot::region::Shard::Na).expect("account");
    let data_dir = backup_root.join(account.id.to_string()).join("Data");
    std::fs::create_dir_all(&data_dir).expect("backup data dir");
    std::fs::write(data_dir.join("RiotGamesPrivateSettings.yaml"), settings).expect("settings");
    account
        .attach_launcher_session(::login::LauncherSessionBackup {
            data_dir,
            captured_at_unix: 100,
            puuid: format!("{name}-puuid"),
            unknown: Default::default(),
        })
        .expect("attach backup");
    account
}

#[cfg(test)]
mod tests {
    use std::fs;

    use tempfile::tempdir;

    use super::*;
    use ::login::AccountId;

    #[test]
    fn loading_accounts_removes_unreferenced_backup_slots() {
        let dir = tempdir().expect("temp dir");
        let repo = AccountRepository::new(dir.path().join("accounts.json"));
        let backup_root = repo.launcher_backups_dir();
        let account = account_with_backup(
            &backup_root,
            "Current",
            "psl:
        authorization:
            riot-client:
                refresh_token: \"refresh-value\"
    ",
        );
        let orphaned_slot = backup_root.join(AccountId::new().to_string());
        fs::create_dir_all(orphaned_slot.join("Data")).expect("orphaned slot");
        let mut state = StoredState::default();
        state.push_account(account.clone());
        repo.save(&state).expect("save state");

        let loaded = load_accounts(&repo).expect("load accounts");

        assert!(!orphaned_slot.exists());
        assert!(backup_root.join(account.id.to_string()).exists());
        assert_eq!(
            loaded.state.accounts[0].launcher_session,
            account.launcher_session
        );
    }

    #[test]
    fn loading_accounts_removes_legacy_launcher_sessions() {
        let dir = tempdir().expect("temp dir");
        let repo = AccountRepository::new(dir.path().join("accounts.json"));
        let backup_root = repo.launcher_backups_dir();
        let legacy = account_with_backup(
            &backup_root,
            "Legacy",
            "riot-login:
      persist:
        session:
          cookies:
            - name: \"ssid\"
              value: \"ssid-value\"
    ",
        );
        let current = account_with_backup(
            &backup_root,
            "Current",
            "psl:
        authorization:
            riot-client:
                refresh_token: \"refresh-value\"
    ",
        );
        let legacy_slot = backup_root.join(legacy.id.to_string());
        let orphaned_legacy_slot = backup_root.join(AccountId::new().to_string());
        fs::create_dir_all(orphaned_legacy_slot.join("Data")).expect("orphaned slot");
        fs::write(
            orphaned_legacy_slot
                .join("Data")
                .join("RiotGamesPrivateSettings.yaml"),
            "riot-login:
      persist:
        session:
          cookies:
            - name: \"ssid\"
              value: \"old\"
    ",
        )
        .expect("orphaned settings");
        let mut state = StoredState::default();
        state.push_account(legacy.clone());
        state.push_account(current.clone());
        repo.save(&state).expect("save state");

        let loaded = load_accounts(&repo).expect("load accounts");

        assert_eq!(loaded.removed_legacy_sessions, vec![legacy.summary()]);
        assert_eq!(loaded.legacy_cleanup_error, None);
        assert!(!legacy_slot.exists());
        assert!(!orphaned_legacy_slot.exists());
        let find = |state: &StoredState, id| {
            state
                .accounts
                .iter()
                .find(|account| account.id == id)
                .cloned()
                .expect("account")
        };
        assert_eq!(find(&loaded.state, legacy.id).launcher_session, None);
        assert_eq!(
            find(&loaded.state, current.id).launcher_session,
            current.launcher_session
        );
        let saved = repo.load().expect("reload saved state");
        assert_eq!(find(&saved, legacy.id).launcher_session, None);
    }
}
