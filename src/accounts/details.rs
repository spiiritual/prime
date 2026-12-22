use iced::futures::stream::{self, StreamExt};

use ::accounts::profile::{
    AccountPenalty, AccountPenaltyDuration, AccountPenaltyStatus, AccountProfile, CompetitiveRank,
};
use ::login::requests;
use ::login::session::{
    ApiIdentity, ResolvedApiCredentials, refreshed_api_session, resolve_credentials,
};
use ::login::{AccountId, AuthSession, LauncherSessionBackup};
use platform::non_empty_string;
use riot::client::{ApiCredentials, RiotApi};
use riot::models::{MmrSeasonInfo, PlayerMmrResponse, PlayerPenaltiesResponse};
use riot::region::ValorantRegion;
use time::OffsetDateTime;
use time::format_description::well_known::Rfc3339;

/// How many accounts sign in and load at once.
const ACCOUNTS_AT_ONCE: usize = 3;

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct RefreshedProfileIdentity {
    pub(crate) account_id: AccountId,
    pub(crate) session: AuthSession,
    pub(crate) launcher_session: Option<LauncherSessionBackup>,
    pub(crate) puuid: String,
    pub(crate) game_name: String,
    pub(crate) tag_line: String,
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub(crate) struct AccountRanksResult {
    pub(crate) ranks: Vec<AccountRankResult>,
    pub(crate) failures: Vec<AccountRankFailure>,
    /// Each account's activity, checked with the same sign-in as its details, when the load was
    /// asked to.
    pub(crate) availability: Option<Vec<AccountActivityCheck>>,
    /// Sessions from accounts that signed in but whose details all failed, so a refreshed token
    /// is still saved.
    pub(crate) refreshed_sessions: Vec<RefreshedApiContext>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct AccountRankResult {
    pub(crate) account_id: AccountId,
    pub(crate) rank: Result<Option<CompetitiveRank>, String>,
    pub(crate) account_level: Result<i64, String>,
    pub(crate) penalty_status: Result<AccountPenaltyStatus, String>,
    pub(crate) session: AuthSession,
    pub(crate) launcher_session: Option<LauncherSessionBackup>,
    pub(crate) identity: ApiIdentity,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct AccountRankFailure {
    pub(crate) account_id: AccountId,
    pub(crate) error: String,
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub(crate) struct AccountAvailabilityRefresh {
    pub(crate) accounts: Vec<AccountActivityCheck>,
    /// API sessions obtained during the checks that the accounts did not have stored yet, so the
    /// next check can reuse them instead of re-authenticating.
    pub(crate) refreshed_sessions: Vec<RefreshedApiContext>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct RefreshedApiContext {
    pub(crate) account_id: AccountId,
    pub(crate) session: AuthSession,
    pub(crate) launcher_session: Option<LauncherSessionBackup>,
    pub(crate) identity: ApiIdentity,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct AccountActivityCheck {
    pub(crate) account_id: AccountId,
    pub(crate) availability: AccountAvailability,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) enum AccountActivity {
    InMatch,
    AgentSelect,
    InLobby,
    Available,
    Unknown(String),
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) enum AccountAvailability {
    Available,
    Unavailable(Busy),
    Unknown { reason: String },
}

/// What an unavailable account is doing in VALORANT.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Busy {
    InMatch,
    AgentSelect,
    InLobby,
}

impl Busy {
    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::InMatch => "in match",
            Self::AgentSelect => "agent select",
            Self::InLobby => "in lobby",
        }
    }
}

impl AccountAvailability {
    pub(crate) fn not_checked() -> Self {
        Self::Unknown {
            reason: "not checked".to_string(),
        }
    }

    pub(crate) fn checking() -> Self {
        Self::Unknown {
            reason: "checking activity".to_string(),
        }
    }

    pub(crate) fn activity_check_failed() -> Self {
        Self::Unknown {
            reason: ACCOUNT_ACTIVITY_FAILED_REASON.to_string(),
        }
    }

    pub(crate) fn unavailable_reason(&self) -> Option<&'static str> {
        match self {
            Self::Unavailable(busy) => Some(busy.label()),
            _ => None,
        }
    }
}

impl From<AccountActivity> for AccountAvailability {
    fn from(activity: AccountActivity) -> Self {
        match activity {
            AccountActivity::InMatch => AccountAvailability::Unavailable(Busy::InMatch),
            AccountActivity::AgentSelect => AccountAvailability::Unavailable(Busy::AgentSelect),
            AccountActivity::InLobby => AccountAvailability::Unavailable(Busy::InLobby),
            AccountActivity::Available => AccountAvailability::Available,
            AccountActivity::Unknown(reason) => AccountAvailability::Unknown { reason },
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) enum AccountActivityProbe {
    Present,
    NotFound,
    Failed(String),
}

pub(crate) const ACCOUNT_ACTIVITY_FAILED_REASON: &str = "activity check failed";

pub(crate) fn competitive_rank_from_mmr(response: &PlayerMmrResponse) -> Option<CompetitiveRank> {
    let competitive = response.queue_skills.competitive.as_ref()?;
    let seasons = &competitive.seasonal_info_by_season_id;

    if let Some(season) = response
        .latest_competitive_update
        .as_ref()
        .and_then(|update| seasons.get(&update.season_id))
    {
        return Some(competitive_rank_from_season(season));
    }

    if let Some(update) = response
        .latest_competitive_update
        .as_ref()
        .filter(|update| update.tier_after_update > 0 || update.ranked_rating_after_update > 0)
    {
        return Some(CompetitiveRank::new(
            update.tier_after_update,
            rank_name_for_competitive_tier(update.tier_after_update),
            update.ranked_rating_after_update,
        ));
    }

    seasons
        .values()
        .find(|season| season_has_rank_data(season))
        .map(competitive_rank_from_season)
}

pub(crate) fn penalty_status_from_response(
    response: &PlayerPenaltiesResponse,
    now: OffsetDateTime,
) -> AccountPenaltyStatus {
    let mut active_penalties = Vec::new();

    for penalty in &response.penalties {
        let expiry = penalty.expiry.as_deref().and_then(parse_penalty_expiry);

        if !penalty_is_active(penalty.expiry.as_deref(), expiry, now) {
            continue;
        }

        active_penalties.push(ActivePenaltySummary {
            penalty: AccountPenalty::new(
                penalty_display_name(response, penalty),
                AccountPenaltyDuration::new(
                    expiry.map(|expiry| expiry.unix_timestamp()),
                    Some(penalty.games_remaining),
                ),
            ),
            sort_key: penalty_duration_sort_key(expiry, penalty.games_remaining),
        });
    }

    if active_penalties.is_empty() {
        AccountPenaltyStatus::NotPenalized
    } else {
        active_penalties.sort_by_key(|penalty| penalty.sort_key);
        AccountPenaltyStatus::Penalized {
            penalties: active_penalties
                .into_iter()
                .map(|summary| summary.penalty)
                .collect(),
        }
    }
}

fn penalty_display_name(
    response: &PlayerPenaltiesResponse,
    penalty: &riot::models::PlayerPenalty,
) -> Option<String> {
    let rating_name = response
        .infractions
        .iter()
        .find(|infraction| infraction.id == penalty.infraction_id)
        .and_then(|infraction| non_empty_string(infraction.rating_name.clone()));

    if penalty.premier_restriction_effect.is_some() {
        return Some(premier_penalty_display_name(penalty));
    }

    rating_name
}

fn premier_penalty_display_name(penalty: &riot::models::PlayerPenalty) -> String {
    let Some(effect) = penalty.premier_restriction_effect.as_ref() else {
        return "Premier Restriction".to_string();
    };

    match effect.restriction_type.trim().to_ascii_uppercase().as_str() {
        "DISQUALIFIED" => "Premier Disqualification".to_string(),
        "RESTRICTION" | "RESTRICTED" => "Premier Restriction".to_string(),
        restriction_type => {
            let restriction_type = restriction_type
                .split('_')
                .filter(|part| !part.is_empty())
                .map(title_case_ascii)
                .collect::<Vec<_>>()
                .join(" ");

            if restriction_type.is_empty() {
                "Premier Restriction".to_string()
            } else {
                format!("Premier {restriction_type}")
            }
        }
    }
}

fn title_case_ascii(value: &str) -> String {
    let mut chars = value.chars();
    let Some(first) = chars.next() else {
        return String::new();
    };

    format!(
        "{}{}",
        first.to_ascii_uppercase(),
        chars.as_str().to_ascii_lowercase()
    )
}

struct ActivePenaltySummary {
    penalty: AccountPenalty,
    sort_key: (i8, i64),
}

fn penalty_duration_sort_key(expiry: Option<OffsetDateTime>, games_remaining: i64) -> (i8, i64) {
    if let Some(expiry) = expiry {
        (0, expiry.unix_timestamp())
    } else if games_remaining > 0 {
        (1, games_remaining)
    } else {
        (2, 0)
    }
}

fn penalty_is_active(
    raw_expiry: Option<&str>,
    expiry: Option<OffsetDateTime>,
    now: OffsetDateTime,
) -> bool {
    match (raw_expiry, expiry) {
        (_, Some(expiry)) => expiry > now,
        (Some(_), None) | (None, None) => true,
    }
}

fn parse_penalty_expiry(expiry: &str) -> Option<OffsetDateTime> {
    OffsetDateTime::parse(expiry.trim(), &Rfc3339).ok()
}

fn competitive_rank_from_season(season: &MmrSeasonInfo) -> CompetitiveRank {
    CompetitiveRank::new(
        season.competitive_tier,
        rank_name_for_competitive_tier(season.competitive_tier),
        season.ranked_rating,
    )
}

fn season_has_rank_data(season: &MmrSeasonInfo) -> bool {
    season.competitive_tier > 0
        || season.ranked_rating > 0
        || season.number_of_games > 0
        || season.games_needed_for_rating > 0
}

pub(crate) fn rank_name_for_competitive_tier(tier: i64) -> String {
    const COMPETITIVE_RANK_NAMES: &[(i64, &str)] = &[
        (3, "Iron 1"),
        (4, "Iron 2"),
        (5, "Iron 3"),
        (6, "Bronze 1"),
        (7, "Bronze 2"),
        (8, "Bronze 3"),
        (9, "Silver 1"),
        (10, "Silver 2"),
        (11, "Silver 3"),
        (12, "Gold 1"),
        (13, "Gold 2"),
        (14, "Gold 3"),
        (15, "Platinum 1"),
        (16, "Platinum 2"),
        (17, "Platinum 3"),
        (18, "Diamond 1"),
        (19, "Diamond 2"),
        (20, "Diamond 3"),
        (21, "Ascendant 1"),
        (22, "Ascendant 2"),
        (23, "Ascendant 3"),
        (24, "Immortal 1"),
        (25, "Immortal 2"),
        (26, "Immortal 3"),
        (27, "Radiant"),
    ];

    COMPETITIVE_RANK_NAMES
        .iter()
        .find_map(|(rank_tier, name)| (*rank_tier == tier).then_some((*name).to_string()))
        .unwrap_or_else(|| {
            if tier > 27 {
                format!("Tier {tier}")
            } else {
                "Unrated".to_string()
            }
        })
}

/// Each account's rank, level and penalties, and its activity too when `check_activity`, so the
/// Accounts tab signs each account in once rather than once per load.
pub(crate) async fn fetch_account_ranks(
    accounts: Vec<AccountProfile>,
    client_version: String,
    check_activity: bool,
) -> AccountRanksResult {
    let api = match RiotApi::shared() {
        Ok(api) => api,
        Err(error) => {
            return AccountRanksResult {
                availability: check_activity.then(|| {
                    accounts
                        .iter()
                        .map(|account| AccountActivityCheck {
                            account_id: account.id,
                            availability: AccountAvailability::activity_check_failed(),
                        })
                        .collect()
                }),
                ranks: Vec::new(),
                failures: accounts
                    .into_iter()
                    .map(|account| AccountRankFailure {
                        account_id: account.id,
                        error: error.to_string(),
                    })
                    .collect(),
                refreshed_sessions: Vec::new(),
            };
        }
    };
    let api = &api;
    let client_version = &client_version;
    let loaded: Vec<_> = stream::iter(accounts)
        .map(|account| fetch_account_rank(api, account, client_version.clone(), check_activity))
        .buffer_unordered(ACCOUNTS_AT_ONCE)
        .collect()
        .await;

    let mut result = AccountRanksResult {
        availability: check_activity.then(Vec::new),
        ..AccountRanksResult::default()
    };
    for (account_id, rank, activity, refreshed) in loaded {
        result.refreshed_sessions.extend(refreshed);
        match rank {
            Ok(rank) => result.ranks.push(rank),
            Err(error) => result
                .failures
                .push(AccountRankFailure { account_id, error }),
        }
        if let (Some(checks), Some(availability)) = (&mut result.availability, activity) {
            checks.push(AccountActivityCheck {
                account_id,
                availability,
            });
        }
    }

    result
}

pub(crate) async fn fetch_account_availabilities(
    accounts: Vec<AccountProfile>,
    client_version: String,
    detail: ActivityDetail,
) -> AccountAvailabilityRefresh {
    let api = match RiotApi::shared() {
        Ok(api) => api,
        Err(_) => {
            return AccountAvailabilityRefresh {
                accounts: accounts
                    .into_iter()
                    .map(|account| AccountActivityCheck {
                        account_id: account.id,
                        availability: AccountAvailability::activity_check_failed(),
                    })
                    .collect(),
                refreshed_sessions: Vec::new(),
            };
        }
    };

    let api = &api;
    let client_version = &client_version;
    let checks: Vec<_> = stream::iter(accounts)
        .map(|account| check_account_availability(api, account, client_version.clone(), detail))
        .buffer_unordered(ACCOUNTS_AT_ONCE)
        .collect()
        .await;

    let mut result = AccountAvailabilityRefresh::default();
    for (check, refreshed) in checks {
        result.accounts.push(check);
        result.refreshed_sessions.extend(refreshed);
    }

    result
}

pub(crate) async fn fetch_account_availability(
    api: &RiotApi,
    account: AccountProfile,
    client_version: String,
) -> AccountActivityCheck {
    check_account_availability(api, account, client_version, ActivityDetail::Full)
        .await
        .0
}

/// Whether the account is in VALORANT, for the settings Apply and Restore warning, with any
/// session the check obtained so the caller can save it.
pub(crate) async fn check_settings_activity(
    account: AccountProfile,
    client_version: String,
) -> (AccountActivityCheck, Option<RefreshedApiContext>) {
    match RiotApi::shared() {
        Ok(api) => {
            check_account_availability(&api, account, client_version, ActivityDetail::InGame).await
        }
        Err(_) => (
            AccountActivityCheck {
                account_id: account.id,
                availability: AccountAvailability::activity_check_failed(),
            },
            None,
        ),
    }
}

async fn check_account_availability(
    api: &RiotApi,
    account: AccountProfile,
    client_version: String,
    detail: ActivityDetail,
) -> (AccountActivityCheck, Option<RefreshedApiContext>) {
    let account_id = account.id;
    let mut refreshed = None;
    let availability = match resolve_credentials(api, &account.login_input(), client_version).await
    {
        Ok(resolved) => {
            let availability = match resolved.region {
                Some(region) => {
                    fetch_resolved_account_activity(api, &resolved.credentials, region, detail)
                        .await
                        .into()
                }
                None => AccountAvailability::activity_check_failed(),
            };
            refreshed = refreshed_api_context(&account, resolved);
            availability
        }
        Err(_) => AccountAvailability::activity_check_failed(),
    };

    (
        AccountActivityCheck {
            account_id,
            availability,
        },
        refreshed,
    )
}

/// The session a request resolved, when it differs from the saved one or found a new region, so
/// the caller saves it and the next request can reuse it.
pub(crate) fn refreshed_api_context(
    account: &AccountProfile,
    resolved: ResolvedApiCredentials,
) -> Option<RefreshedApiContext> {
    let new_region = resolved
        .identity
        .region
        .is_some_and(|region| account.region != Some(region));
    if !new_region && account.session.as_ref() == Some(&resolved.session) {
        return None;
    }
    Some(RefreshedApiContext {
        account_id: account.id,
        session: resolved.session,
        launcher_session: resolved.launcher_session,
        identity: resolved.identity,
    })
}

/// How much of the account's activity a check needs.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum ActivityDetail {
    /// Match, agent select or lobby, for the Accounts tab and Launch's warning.
    Full,
    /// Only whether the account is in the game: match or party. One request fewer.
    InGame,
}

async fn fetch_resolved_account_activity(
    api: &RiotApi,
    credentials: &ApiCredentials,
    region: ValorantRegion,
    detail: ActivityDetail,
) -> AccountActivity {
    let pregame = async {
        match detail {
            ActivityDetail::Full => {
                account_activity_probe(&api.pregame_player(credentials, region).await)
            }
            // Agent select is covered by the party request: players stay in their party.
            ActivityDetail::InGame => AccountActivityProbe::NotFound,
        }
    };
    let (current_game, pregame, party) = iced::futures::join!(
        async { account_activity_probe(&api.current_game_player(credentials, region).await) },
        pregame,
        async { account_activity_probe(&api.party_player(credentials, region).await) },
    );

    classify_account_activity(current_game, pregame, party)
}

pub(crate) fn account_activity_probe<T>(
    result: &Result<Option<T>, riot::client::RiotApiError>,
) -> AccountActivityProbe {
    match result {
        Ok(Some(_)) => AccountActivityProbe::Present,
        Ok(None) => AccountActivityProbe::NotFound,
        Err(_) => AccountActivityProbe::Failed(ACCOUNT_ACTIVITY_FAILED_REASON.to_string()),
    }
}

pub(crate) fn classify_account_activity(
    current_game: AccountActivityProbe,
    pregame: AccountActivityProbe,
    party: AccountActivityProbe,
) -> AccountActivity {
    match current_game {
        AccountActivityProbe::Present => AccountActivity::InMatch,
        AccountActivityProbe::Failed(error) => AccountActivity::Unknown(error),
        AccountActivityProbe::NotFound => match pregame {
            AccountActivityProbe::Present => AccountActivity::AgentSelect,
            AccountActivityProbe::Failed(error) => AccountActivity::Unknown(error),
            AccountActivityProbe::NotFound => match party {
                AccountActivityProbe::Present => AccountActivity::InLobby,
                AccountActivityProbe::Failed(error) => AccountActivity::Unknown(error),
                AccountActivityProbe::NotFound => AccountActivity::Available,
            },
        },
    }
}

/// The account's details and, when `check_activity`, its activity, all requested at once after
/// one sign-in. When every detail fails, the session it signed in with comes back on its own.
async fn fetch_account_rank(
    api: &RiotApi,
    account: AccountProfile,
    client_version: String,
    check_activity: bool,
) -> (
    AccountId,
    Result<AccountRankResult, String>,
    Option<AccountAvailability>,
    Option<RefreshedApiContext>,
) {
    let account_id = account.id;
    let failed_activity = check_activity.then(AccountAvailability::activity_check_failed);
    let resolved = match resolve_credentials(api, &account.login_input(), client_version).await {
        Ok(resolved) => resolved,
        Err(error) => return (account_id, Err(error), failed_activity, None),
    };
    let credentials = &resolved.credentials;
    let (rank, account_level, penalty_status, activity) = iced::futures::join!(
        async {
            api.player_mmr(credentials, &credentials.puuid)
                .await
                .map(|response| competitive_rank_from_mmr(&response))
                .map_err(|error| error.to_string())
        },
        async {
            api.account_xp(credentials)
                .await
                .map(|response| response.progress.level)
                .map_err(|error| error.to_string())
        },
        async {
            api.player_penalties(credentials)
                .await
                .map(|response| penalty_status_from_response(&response, OffsetDateTime::now_utc()))
                .map_err(|error| error.to_string())
        },
        async {
            match (check_activity, resolved.region) {
                (false, _) => None,
                (true, Some(region)) => Some(
                    fetch_resolved_account_activity(api, credentials, region, ActivityDetail::Full)
                        .await
                        .into(),
                ),
                (true, None) => failed_activity.clone(),
            }
        },
    );

    if let (Err(rank_error), Err(level_error), Err(penalty_error)) =
        (&rank, &account_level, &penalty_status)
    {
        let error = format!(
            "rank unavailable: {rank_error}; level unavailable: {level_error}; penalty status unavailable: {penalty_error}"
        );
        return (
            account_id,
            Err(error),
            activity,
            refreshed_api_context(&account, resolved),
        );
    }

    let rank = AccountRankResult {
        account_id,
        rank,
        account_level,
        penalty_status,
        session: resolved.session,
        launcher_session: resolved.launcher_session,
        identity: resolved.identity,
    };
    (account_id, Ok(rank), activity, None)
}

pub(crate) async fn fetch_profile_identity(
    account: AccountProfile,
) -> Result<RefreshedProfileIdentity, String> {
    let api = RiotApi::shared().map_err(|error| error.to_string())?;
    let api_session = refreshed_api_session(&api, &account.login_input()).await?;
    let session = api_session.session;
    let player_info = requests::player_info(&api, &session.access_token)
        .await
        .map_err(|error| error.to_string())?;

    Ok(RefreshedProfileIdentity {
        account_id: account.id,
        session,
        launcher_session: api_session.launcher_session,
        puuid: player_info.sub,
        game_name: player_info.acct.game_name,
        tag_line: player_info.acct.tag_line,
    })
}

#[cfg(test)]
mod tests {
    use riot::models::{PlayerMmrResponse, PlayerPenaltiesResponse};

    use super::*;

    use ::accounts::profile::{AccountPenalty, AccountPenaltyDuration, AccountPenaltyStatus};

    #[test]
    fn account_activity_classification_uses_priority_order() {
        assert_eq!(
            classify_account_activity(
                AccountActivityProbe::Present,
                AccountActivityProbe::Present,
                AccountActivityProbe::Present,
            ),
            AccountActivity::InMatch
        );
        assert_eq!(
            classify_account_activity(
                AccountActivityProbe::NotFound,
                AccountActivityProbe::Present,
                AccountActivityProbe::Present,
            ),
            AccountActivity::AgentSelect
        );
        assert_eq!(
            classify_account_activity(
                AccountActivityProbe::NotFound,
                AccountActivityProbe::NotFound,
                AccountActivityProbe::Present,
            ),
            AccountActivity::InLobby
        );
    }

    #[test]
    fn account_activity_classification_treats_all_missing_as_available() {
        assert_eq!(
            classify_account_activity(
                AccountActivityProbe::NotFound,
                AccountActivityProbe::NotFound,
                AccountActivityProbe::NotFound,
            ),
            AccountActivity::Available
        );
    }

    #[test]
    fn account_activity_classification_treats_errors_as_unknown() {
        assert_eq!(
            classify_account_activity(
                AccountActivityProbe::Failed("activity check failed".to_string()),
                AccountActivityProbe::NotFound,
                AccountActivityProbe::NotFound,
            ),
            AccountActivity::Unknown("activity check failed".to_string())
        );
    }

    #[test]
    fn competitive_rank_from_mmr_uses_latest_competitive_season() {
        let response: PlayerMmrResponse = serde_json::from_value(serde_json::json!({
            "Version": 1,
            "Subject": "puuid",
            "QueueSkills": {
                "competitive": {
                    "SeasonalInfoBySeasonID": {
                        "old-season": {
                            "SeasonID": "old-season",
                            "CompetitiveTier": 12,
                            "RankedRating": 80,
                            "NumberOfGames": 9,
                            "GamesNeededForRating": 0
                        },
                        "current-season": {
                            "SeasonID": "current-season",
                            "CompetitiveTier": 15,
                            "RankedRating": 42,
                            "NumberOfGames": 12,
                            "GamesNeededForRating": 0
                        }
                    }
                }
            },
            "LatestCompetitiveUpdate": {
                "SeasonID": "current-season",
                "TierAfterUpdate": 15,
                "RankedRatingAfterUpdate": 42
            }
        }))
        .expect("mmr");

        let rank = competitive_rank_from_mmr(&response).expect("rank");

        assert_eq!(rank.rank_name, "Platinum 1");
        assert_eq!(rank.ranked_rating, 42);
        assert_eq!(rank.label(), "Platinum 1 - 42 RR");
    }

    #[test]
    fn competitive_rank_names_known_tiers() {
        assert_eq!(rank_name_for_competitive_tier(0), "Unrated");
        assert_eq!(rank_name_for_competitive_tier(21), "Ascendant 1");
        assert_eq!(rank_name_for_competitive_tier(27), "Radiant");
    }

    #[test]
    fn penalty_status_detects_empty_active_expired_and_missing_expiry() {
        let now = time::OffsetDateTime::from_unix_timestamp(1_800_000_000).unwrap();

        assert_eq!(
            penalty_status_from_response(&penalty_response(std::iter::empty()), now),
            AccountPenaltyStatus::NotPenalized
        );
        assert_eq!(
            penalty_status_from_response(&penalty_response([Some("2027-02-01T00:00:00Z")]), now),
            AccountPenaltyStatus::penalized_for(
                Some("Queue Dodge".to_string()),
                AccountPenaltyDuration::new(
                    Some(expiry_timestamp("2027-02-01T00:00:00Z")),
                    Some(1)
                )
            )
        );
        assert_eq!(
            penalty_status_from_response(&penalty_response([Some("2027-01-01T00:00:00Z")]), now),
            AccountPenaltyStatus::NotPenalized
        );
        assert_eq!(
            penalty_status_from_response(&penalty_response([None]), now),
            AccountPenaltyStatus::penalized_for(
                Some("Queue Dodge".to_string()),
                AccountPenaltyDuration::new(None, Some(1))
            )
        );
    }

    #[test]
    fn penalty_status_treats_invalid_expiry_as_active() {
        let now = time::OffsetDateTime::from_unix_timestamp(1_800_000_000).unwrap();

        assert_eq!(
            penalty_status_from_response(&penalty_response([Some("not-a-date")]), now),
            AccountPenaltyStatus::penalized_for(
                Some("Queue Dodge".to_string()),
                AccountPenaltyDuration::new(None, Some(1))
            )
        );
    }

    #[test]
    fn penalty_status_includes_all_active_penalties() {
        let now = time::OffsetDateTime::from_unix_timestamp(1_800_000_000).unwrap();

        assert_eq!(
            penalty_status_from_response(
                &penalty_response([Some("2027-02-01T00:00:00Z"), Some("2027-03-01T00:00:00Z")]),
                now
            ),
            AccountPenaltyStatus::Penalized {
                penalties: vec![
                    AccountPenalty::new(
                        Some("Queue Dodge".to_string()),
                        AccountPenaltyDuration::new(
                            Some(expiry_timestamp("2027-02-01T00:00:00Z")),
                            Some(1)
                        )
                    ),
                    AccountPenalty::new(
                        Some("Queue Dodge".to_string()),
                        AccountPenaltyDuration::new(
                            Some(expiry_timestamp("2027-03-01T00:00:00Z")),
                            Some(1)
                        )
                    )
                ]
            }
        );
    }

    #[test]
    fn penalty_status_uses_premier_effect_in_display_name() {
        let now = time::OffsetDateTime::from_unix_timestamp(1_800_000_000).unwrap();
        let response: PlayerPenaltiesResponse = serde_json::from_value(serde_json::json!({
            "Subject": "puuid",
            "Penalties": [{
                "ID": "penalty-id",
                "IssuingGameStartUnixMillis": 1_800_000_000_000i64,
                "IssuingMatchID": "match-id",
                "Expiry": "2027-02-01T00:00:00Z",
                "GamesRemaining": 0,
                "ApplyToAllPlatforms": true,
                "ApplyToPlatforms": ["PC"],
                "ApplyToPlatformGroups": ["riot"],
                "InfractionID": "infraction-id",
                "Origin": "automated",
                "ForgivenessIneligible": false,
                "IsAutomatedDetection": true,
                "PenaltyInfo": null,
                "DelayedPenaltyEffect": null,
                "GameBanEffect": null,
                "QueueDelayEffect": null,
                "QueueRestrictionEffect": null,
                "RankedRatingPenaltyEffect": null,
                "RiotRestrictionEffect": null,
                "RMSNotifyEffect": null,
                "WarningEffect": null,
                "XPMultiplierEffect": null,
                "PremierRestrictionEffect": {
                    "RestrictionType": "DISQUALIFIED",
                    "SeasonID": "season-id",
                    "Source": "COMMS_RESTRICTION"
                }
            }],
            "Infractions": [{
                "ID": "infraction-id",
                "Name": "comms",
                "RatingName": "comms"
            }],
            "Version": 1
        }))
        .expect("penalty response");

        assert_eq!(
            penalty_status_from_response(&response, now),
            AccountPenaltyStatus::penalized_for(
                Some("Premier Disqualification".to_string()),
                AccountPenaltyDuration::new(Some(expiry_timestamp("2027-02-01T00:00:00Z")), None)
            )
        );
    }

    #[test]
    fn penalty_status_humanizes_unknown_premier_restriction_type() {
        let now = time::OffsetDateTime::from_unix_timestamp(1_800_000_000).unwrap();
        let response: PlayerPenaltiesResponse = serde_json::from_value(serde_json::json!({
            "Subject": "puuid",
            "Penalties": [{
                "ID": "penalty-id",
                "IssuingGameStartUnixMillis": 1_800_000_000_000i64,
                "IssuingMatchID": "match-id",
                "Expiry": "2027-02-01T00:00:00Z",
                "GamesRemaining": 0,
                "ApplyToAllPlatforms": true,
                "ApplyToPlatforms": ["PC"],
                "ApplyToPlatformGroups": ["riot"],
                "InfractionID": "infraction-id",
                "Origin": "automated",
                "ForgivenessIneligible": false,
                "IsAutomatedDetection": true,
                "PenaltyInfo": null,
                "DelayedPenaltyEffect": null,
                "GameBanEffect": null,
                "QueueDelayEffect": null,
                "QueueRestrictionEffect": null,
                "RankedRatingPenaltyEffect": null,
                "RiotRestrictionEffect": null,
                "RMSNotifyEffect": null,
                "WarningEffect": null,
                "XPMultiplierEffect": null,
                "PremierRestrictionEffect": {
                    "RestrictionType": "MATCHMAKING_LOCK",
                    "SeasonID": "season-id",
                    "Source": "source"
                }
            }],
            "Infractions": [{
                "ID": "infraction-id",
                "Name": "unknown",
                "RatingName": "unknown"
            }],
            "Version": 1
        }))
        .expect("penalty response");

        assert_eq!(
            penalty_status_from_response(&response, now),
            AccountPenaltyStatus::penalized_for(
                Some("Premier Matchmaking Lock".to_string()),
                AccountPenaltyDuration::new(Some(expiry_timestamp("2027-02-01T00:00:00Z")), None)
            )
        );
    }

    fn expiry_timestamp(value: &str) -> i64 {
        time::OffsetDateTime::parse(value, &time::format_description::well_known::Rfc3339)
            .unwrap()
            .unix_timestamp()
    }

    fn penalty_response(
        expiries: impl IntoIterator<Item = Option<&'static str>>,
    ) -> PlayerPenaltiesResponse {
        let penalties = expiries
            .into_iter()
            .enumerate()
            .map(|(index, expiry)| {
                serde_json::json!({
                    "ID": format!("penalty-{index}"),
                    "IssuingGameStartUnixMillis": 1_800_000_000_000i64,
                    "IssuingMatchID": "match-id",
                    "Expiry": expiry,
                    "GamesRemaining": 1,
                    "ApplyToAllPlatforms": true,
                    "ApplyToPlatforms": ["PC"],
                    "ApplyToPlatformGroups": ["riot"],
                    "InfractionID": "infraction-id",
                    "Origin": "automated",
                    "ForgivenessIneligible": false,
                    "IsAutomatedDetection": true,
                    "PenaltyInfo": null,
                    "DelayedPenaltyEffect": null,
                    "GameBanEffect": null,
                    "QueueDelayEffect": null,
                    "QueueRestrictionEffect": null,
                    "RankedRatingPenaltyEffect": null,
                    "RiotRestrictionEffect": null,
                    "RMSNotifyEffect": null,
                    "WarningEffect": null,
                    "XPMultiplierEffect": null,
                    "PremierRestrictionEffect": null
                })
            })
            .collect::<Vec<_>>();

        serde_json::from_value(serde_json::json!({
            "Subject": "puuid",
            "Penalties": penalties,
            "Infractions": [{
                "ID": "infraction-id",
                "Name": "queue dodge",
                "RatingName": "Queue Dodge"
            }],
            "Version": 1
        }))
        .expect("penalty response")
    }
}
