//! Signing in as a Riot account. Nothing here depends on account profiles.

pub mod capture;
pub mod files;
pub mod input;
pub mod requests;
pub mod riot_client;
pub mod session;
pub mod switch;

pub use input::{AccountSessionError, LoginInput, check_puuid};

use std::fmt;
use std::path::PathBuf;

use platform::UnknownFields;
use serde::{Deserialize, Serialize};
use time::OffsetDateTime;
use uuid::Uuid;

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct AccountId(Uuid);

impl AccountId {
    pub fn new() -> Self {
        Self(Uuid::new_v4())
    }
}

impl Default for AccountId {
    fn default() -> Self {
        Self::new()
    }
}

impl fmt::Display for AccountId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}

#[derive(Clone, Eq, PartialEq, Serialize, Deserialize)]
pub struct AuthSession {
    pub access_token: String,
    pub id_token: Option<String>,
    pub entitlements_token: Option<String>,
    pub token_type: String,
    pub expires_at_unix: Option<i64>,
    #[serde(flatten)]
    pub unknown: UnknownFields,
}

impl fmt::Debug for AuthSession {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AuthSession")
            .field("access_token", &"<redacted>")
            .field("id_token", &self.id_token.as_ref().map(|_| "<redacted>"))
            .field(
                "entitlements_token",
                &self.entitlements_token.as_ref().map(|_| "<redacted>"),
            )
            .field("token_type", &self.token_type)
            .field("expires_at_unix", &self.expires_at_unix)
            .finish()
    }
}

impl AuthSession {
    pub fn new(
        access_token: impl Into<String>,
        id_token: Option<String>,
        entitlements_token: Option<String>,
        token_type: impl Into<String>,
        expires_in_seconds: Option<i64>,
        now_unix: i64,
    ) -> Self {
        let expires_at_unix = expires_in_seconds.map(|seconds| now_unix + seconds);

        Self {
            access_token: access_token.into(),
            id_token,
            entitlements_token,
            token_type: token_type.into(),
            expires_at_unix,
            unknown: Default::default(),
        }
    }

    /// Counts a token as expired a minute early, so one that runs out between this check and
    /// the request it's for isn't sent and rejected.
    pub fn is_expired_at(&self, now_unix: i64) -> bool {
        const MARGIN_SECONDS: i64 = 60;
        self.expires_at_unix
            .is_some_and(|expires_at| expires_at <= now_unix + MARGIN_SECONDS)
    }

    pub fn is_expired(&self) -> bool {
        self.is_expired_at(OffsetDateTime::now_utc().unix_timestamp())
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct LauncherSessionBackup {
    pub data_dir: PathBuf,
    pub captured_at_unix: i64,
    pub puuid: String,
    #[serde(flatten)]
    pub unknown: UnknownFields,
}

impl LauncherSessionBackup {
    pub fn private_settings_path(&self) -> PathBuf {
        self.data_dir.join("RiotGamesPrivateSettings.yaml")
    }

    pub fn is_ready(&self) -> bool {
        !self.puuid.trim().is_empty() && self.private_settings_path().is_file()
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use tempfile::tempdir;

    use super::*;

    #[test]
    fn a_token_counts_as_expired_a_minute_before_it_runs_out() {
        let session = AuthSession::new("token", None, None, "Bearer", Some(3600), 1_000);

        assert!(!session.is_expired_at(1_000 + 3600 - 61));
        assert!(session.is_expired_at(1_000 + 3600 - 60));
    }

    #[test]
    fn redacts_auth_session_debug() {
        let session = AuthSession::new(
            "secret-access-token",
            Some("secret-id-token".to_string()),
            Some("secret-entitlement-token".to_string()),
            "Bearer",
            Some(3600),
            100,
        );

        let debug = format!("{session:?}");

        assert!(debug.contains("<redacted>"));
        assert!(!debug.contains("secret-access-token"));
        assert!(!debug.contains("secret-id-token"));
        assert!(!debug.contains("secret-entitlement-token"));
    }

    #[test]
    fn launcher_session_backup_requires_private_settings_file() {
        let dir = tempdir().expect("backup dir");
        let backup = LauncherSessionBackup {
            data_dir: dir.path().to_path_buf(),
            captured_at_unix: 100,
            puuid: "puuid-a".to_string(),
            unknown: Default::default(),
        };

        assert!(!backup.is_ready());

        fs::write(backup.private_settings_path(), "settings").expect("private settings");

        assert!(backup.is_ready());
    }
}
