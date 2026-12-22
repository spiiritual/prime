use thiserror::Error;

use crate::account::{AuthSession, LauncherSessionBackup};
use crate::riot::region::{Shard, ValorantRegion};

/// What signing in as a Riot account needs to know about it.
#[derive(Clone, Debug, Default)]
pub struct LoginInput {
    pub puuid: Option<String>,
    pub region: Option<ValorantRegion>,
    pub shard: Shard,
    pub session: Option<AuthSession>,
    pub launcher_session: Option<LauncherSessionBackup>,
}

impl LoginInput {
    /// Checks that a Riot login belongs to this account.
    pub fn check_puuid(&self, puuid: &str) -> Result<(), AccountSessionError> {
        check_puuid(self.puuid.as_deref(), puuid)
    }
}

/// Checks that a Riot login's PUUID is the expected one. Without a known PUUID yet, any account
/// is accepted.
pub fn check_puuid(expected: Option<&str>, actual: &str) -> Result<(), AccountSessionError> {
    let actual = actual.trim();

    match expected.filter(|expected| !expected.trim().is_empty()) {
        Some(expected) if !expected.eq_ignore_ascii_case(actual) => {
            Err(AccountSessionError::PuuidMismatch {
                expected: expected.to_string(),
                actual: actual.to_string(),
            })
        }
        _ => Ok(()),
    }
}

#[derive(Debug, Error, Eq, PartialEq)]
pub enum AccountSessionError {
    #[error("captured launcher session did not include a PUUID")]
    MissingCapturedPuuid,
    #[error("this Riot login belongs to PUUID `{actual}`, but this profile is `{expected}`")]
    PuuidMismatch { expected: String, actual: String },
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_login_for_another_puuid_is_refused() {
        assert_eq!(
            check_puuid(Some("puuid-a"), "puuid-b"),
            Err(AccountSessionError::PuuidMismatch {
                expected: "puuid-a".into(),
                actual: "puuid-b".into()
            })
        );
    }

    #[test]
    fn puuids_match_in_any_case_and_ignore_spaces() {
        assert!(check_puuid(Some("puuid-a"), " PUUID-A ").is_ok());
    }

    #[test]
    fn an_account_without_a_puuid_accepts_any_login() {
        assert!(check_puuid(None, "puuid-b").is_ok());
        assert!(check_puuid(Some("  "), "puuid-b").is_ok());
    }
}
