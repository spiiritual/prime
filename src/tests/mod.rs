use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use riot::chat_proxy::{ChatProxy, PresenceStatus};
use riot::region::{Shard, ValorantRegion};
use tempfile::tempdir;

use super::app::apply_account_detail_results;
use super::{Dialog, QuitAction, Tab};
use super::{
    Message, PendingSettingsChange, PendingSettingsCheck, PresetNamePrompt, PresetNameTarget,
    PrimeApp, SettingsChange, Status, StatusKind, countdown_timer_interval, status_bar_visible,
    status_spinner_active, status_time_left, status_visible_at,
};
use crate::accounts::details::{
    AccountActivity, AccountAvailability, AccountAvailabilityRefresh, Busy, RefreshedApiContext,
};
use crate::aim_trainer::{AimMessage, AimPhase};
use crate::launch::{
    LaunchMessage, LaunchPreflightDecision, StatusLaunchFailure, UnavailableLaunchWarning,
    cancel_unavailable_launch_state, launch_preflight_decision,
};
use crate::live_match::data::{
    LiveMatch, LiveMatchError, LiveMatchResult, MatchPhase, shown_weapons,
};
use crate::loadout::data::tests::{battle_pass_display, battle_pass_with_chapters, loaded_loadout};
use crate::loadout::data::{BattlePassProgressDisplay, LoadoutResult, LoadoutSummary};
use crate::login::LoginMessage;
use crate::login::transfer::masked_account_export_payload;
use crate::presets::data::{
    AppliedGameSettingsResult, RestoredGameSettingsResult, SavedGameSettingsResult,
};
use crate::shop::data::tests::{
    bundle_item_json, featured_bundle_json, priced_bundle_json, summary_with_bundles,
};
use crate::shop::data::{BundleItem, StoreSummary};
use ::accounts::loading::account_with_backup;
use ::accounts::loading::load_accounts;
use ::accounts::presets::{
    GameSettingsProfileMetadata, GameSettingsProfilePurpose, GameSettingsProfileSummary,
};
use ::accounts::profile::{AccountPenaltyStatus, AccountProfile, CompetitiveRank};
use ::accounts::storage::{AccountRepository, StoredState};
use ::login::capture::CapturedAccountDraft;
use ::login::files::CapturedLauncherSession;
use ::login::session::ApiIdentity;
use ::login::session::redirect_url_for_subject;
use ::login::switch::LaunchAccountResult;
use ::login::{AccountId, AuthSession, LauncherSessionBackup};

mod accounts;
mod aim_trainer;
mod app_lifecycle;
mod chat_proxy;
mod launch;
mod live_match;
mod loadout;
mod settings_profiles;
mod shell;
mod shop;
mod tab_loading;

#[test]
fn the_apps_tests_may_not_touch_the_real_pc() {
    assert!(!platform::real_pc::allowed());
}

#[cfg(not(feature = "image-viewer-testing"))]
#[test]
fn image_viewer_is_disabled_without_testing_feature() {
    assert!(!crate::image_viewer_enabled());
}

#[cfg(feature = "image-viewer-testing")]
#[test]
fn image_viewer_can_be_enabled_for_testing_builds() {
    assert!(crate::image_viewer_enabled());
}

fn test_app(repo_dir: &Path) -> PrimeApp {
    let (mut app, _) = PrimeApp::boot();
    app.repo = AccountRepository::new(repo_dir.join("accounts.json"));
    app.state = StoredState::default();
    app.accounts_loaded = true;
    app.login.pending_account = None;
    app.login.show_add_account_prompt = false;
    app.login.launcher_capture_in_progress = false;
    app.login.launcher_capture_kind = None;
    app.status = Status::default();
    app
}

fn captured_account_draft(
    backup_root: &Path,
    puuid: &str,
    game_name: &str,
    tag_line: &str,
    shard: Shard,
) -> CapturedAccountDraft {
    let account_id = AccountId::new();
    let data_dir = backup_root.join(account_id.to_string()).join("Data");
    fs::create_dir_all(&data_dir).expect("backup data dir");
    fs::write(data_dir.join("RiotGamesPrivateSettings.yaml"), "settings")
        .expect("private settings");
    CapturedAccountDraft {
        account_id,
        backup: LauncherSessionBackup {
            data_dir,
            captured_at_unix: 100,
            puuid: puuid.to_string(),
            unknown: Default::default(),
        },
        puuid: puuid.to_string(),
        game_name: Some(game_name.to_string()),
        tag_line: Some(tag_line.to_string()),
        shard,
        session: Some(AuthSession::new(
            "access",
            Some("id".to_string()),
            Some("entitlement".to_string()),
            "Bearer",
            Some(3600),
            100,
        )),
    }
}

/// Puts the app in a login capture that has opened Riot Client and is waiting for a sign-in.
fn waiting_login_capture(
    app: &mut PrimeApp,
    target: crate::login::capture::LoginCaptureTarget,
) -> iced::task::Handle {
    let (_, handle) = iced::Task::<Message>::none().abortable();
    app.login.launcher_capture_in_progress = true;
    app.login.launcher_capture_kind = Some(target.kind());
    app.login.login_capture = Some(crate::login::capture::LoginCapture {
        wait: Some(handle.clone()),
        ..crate::login::capture::LoginCapture::new(target)
    });
    handle
}

/// Puts the app in a login capture that is still closing and reopening Riot Client.
fn preparing_login_capture(app: &mut PrimeApp, target: crate::login::capture::LoginCaptureTarget) {
    app.login.launcher_capture_in_progress = true;
    app.login.launcher_capture_kind = Some(target.kind());
    app.login.login_capture = Some(crate::login::capture::LoginCapture::new(target));
}

fn empty_store_summary() -> StoreSummary {
    StoreSummary {
        currency_balances: vec![],
        currency_balance_error: None,
        featured_bundles: vec![],
        daily_offers: vec![],
        daily_remaining_seconds: 86_400,
        bundle_remaining_seconds: 86_400,
        night_market_remaining_seconds: None,
        loaded_at: iced::time::Instant::now(),
        night_market_offers: vec![],
        accessory_remaining_seconds: None,
        accessory_offers: vec![],
    }
}

fn availability_refresh(
    account_id: AccountId,
    launcher_session: Option<LauncherSessionBackup>,
) -> Message {
    Message::AccountAvailabilitiesLoaded(AccountAvailabilityRefresh {
        accounts: vec![],
        refreshed_sessions: vec![RefreshedApiContext {
            account_id,
            session: AuthSession::new("fresh", None, None, "Bearer", Some(3600), 100),
            launcher_session,
            identity: ApiIdentity {
                puuid: "Main-puuid".to_string(),
                game_name: None,
                tag_line: None,
                shard: Shard::Na,
                region: None,
            },
        }],
    })
}

fn accounts_tab_app(dir: &Path) -> (PrimeApp, AccountProfile) {
    let mut app = test_app(dir);
    let mut account = AccountProfile::new("Main", Shard::Na).expect("account");
    account.puuid = Some("puuid-a".to_string());
    app.state.push_account(account.clone());
    app.state.select_account(account.id);
    app.client_version_input = "release-1".to_string();
    app.active_tab = crate::Tab::Accounts;
    (app, account)
}

fn two_account_app(dir: &Path) -> (PrimeApp, AccountProfile, AccountProfile) {
    let mut app = test_app(dir);
    let main = AccountProfile::new("Main", Shard::Na).expect("main");
    let alt = AccountProfile::new("Alt", Shard::Na).expect("alt");
    app.state.push_account(main.clone());
    app.state.push_account(alt.clone());
    app.state.select_account(main.id);
    app.client_version_input = "release-1".to_string();
    (app, main, alt)
}

fn settings_api_identity() -> ApiIdentity {
    ApiIdentity {
        puuid: "Main-puuid".to_string(),
        game_name: None,
        tag_line: None,
        shard: Shard::Na,
        region: None,
    }
}

fn applied(
    account_id: AccountId,
    source_profile: GameSettingsProfileMetadata,
    backup_profile: Option<GameSettingsProfileMetadata>,
) -> Message {
    Message::SavedSettingsApplied(Ok(AppliedGameSettingsResult {
        account_id,
        session: AuthSession::new("fresh", None, None, "Bearer", Some(3600), 100),
        launcher_session: None,
        identity: settings_api_identity(),
        source_profile,
        backup_profile,
    }))
}

#[test]
fn window_icon_decodes() {
    assert!(crate::window_icon().is_some());
}
