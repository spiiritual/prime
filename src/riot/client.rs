use reqwest::StatusCode;
use reqwest::header::{ACCEPT, AUTHORIZATION, CONTENT_TYPE};
use serde::de::{DeserializeOwned, IgnoredAny};
use thiserror::Error;

use crate::riot::region::{Shard, ValorantRegion};

const HTTP_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(20);
const USER_AGENT_VALUE: &str = concat!("prime/", env!("CARGO_PKG_VERSION"));

use super::endpoints::{
    CLIENT_PLATFORM, HEADER_CLIENT_PLATFORM, HEADER_CLIENT_VERSION, HEADER_ENTITLEMENTS,
    account_xp_url, content_url, contracts_url, current_game_loadouts_url, current_game_match_url,
    current_game_player_url, name_service_url, party_player_url, player_loadout_url,
    player_mmr_url, player_penalties_url, player_preference_get_url, player_preference_save_url,
    pregame_loadouts_url, pregame_match_url, pregame_player_url, storefront_url, wallet_url,
};
use super::models::{
    AccountXpResponse, ContractsResponse, CoreGameLoadoutsResponse, CoreGameMatchResponse,
    GameContentResponse, GamePlayerResponse, NameServiceEntry, PlayerLoadoutResponse,
    PlayerMmrResponse, PlayerPenaltiesResponse, PregameLoadoutsResponse, PregameMatchResponse,
    StorefrontResponse, WalletResponse,
};

#[derive(Clone, Eq, PartialEq)]
pub struct ApiCredentials {
    pub access_token: String,
    pub entitlements_token: String,
    pub client_version: String,
    pub shard: Shard,
    pub puuid: String,
}

impl std::fmt::Debug for ApiCredentials {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ApiCredentials")
            .field("access_token", &"<redacted>")
            .field("entitlements_token", &"<redacted>")
            .field("client_version", &self.client_version)
            .field("shard", &self.shard)
            .field("puuid", &self.puuid)
            .finish()
    }
}

impl ApiCredentials {
    pub fn validate(&self) -> Result<(), RiotApiError> {
        if self.access_token.trim().is_empty() {
            return Err(RiotApiError::MissingField("access token"));
        }

        if self.entitlements_token.trim().is_empty() {
            return Err(RiotApiError::MissingField("entitlements token"));
        }

        if self.client_version.trim().is_empty() {
            return Err(RiotApiError::MissingField("client version"));
        }

        if self.puuid.trim().is_empty() {
            return Err(RiotApiError::MissingField("PUUID"));
        }

        Ok(())
    }
}

#[derive(Clone)]
pub struct RiotApi {
    client: reqwest::Client,
}

impl RiotApi {
    pub fn new() -> Result<Self, RiotApiError> {
        let client = reqwest::Client::builder()
            .timeout(HTTP_TIMEOUT)
            .user_agent(USER_AGENT_VALUE)
            .build()?;

        Ok(Self { client })
    }

    /// One client for the whole app, so requests to the same Riot host reuse connections.
    /// `reqwest::Client` is reference-counted, so each clone shares the same pool.
    pub fn shared() -> Result<Self, RiotApiError> {
        static SHARED: std::sync::LazyLock<Result<RiotApi, String>> =
            std::sync::LazyLock::new(|| RiotApi::new().map_err(|error| error.to_string()));

        SHARED
            .as_ref()
            .cloned()
            .map_err(|error| RiotApiError::ClientSetup(error.clone()))
    }

    /// The underlying HTTP client, for requests made outside this module.
    pub fn http(&self) -> &reqwest::Client {
        &self.client
    }

    pub async fn get_player_preference(
        &self,
        base_url: &str,
        access_token: &str,
        preference_type: &str,
    ) -> Result<serde_json::Value, RiotApiError> {
        if access_token.trim().is_empty() {
            return Err(RiotApiError::MissingField("access token"));
        }

        self.client
            .get(player_preference_get_url(base_url, preference_type))
            .header(ACCEPT, "application/json")
            .bearer_auth(access_token)
            .send()
            .await?
            .error_for_status()?
            .json()
            .await
            .map_err(RiotApiError::Http)
    }

    pub async fn save_player_preference(
        &self,
        base_url: &str,
        access_token: &str,
        body: &serde_json::Value,
    ) -> Result<(), RiotApiError> {
        if access_token.trim().is_empty() {
            return Err(RiotApiError::MissingField("access token"));
        }

        self.client
            .put(player_preference_save_url(base_url))
            .header(ACCEPT, "application/json")
            .header(CONTENT_TYPE, "application/json")
            .bearer_auth(access_token)
            .json(body)
            .send()
            .await?
            .error_for_status()?;

        Ok(())
    }

    pub async fn storefront(
        &self,
        credentials: &ApiCredentials,
    ) -> Result<StorefrontResponse, RiotApiError> {
        self.post_valorant_json(
            storefront_url(credentials.shard, &credentials.puuid),
            credentials,
        )
        .await
    }

    pub async fn wallet(
        &self,
        credentials: &ApiCredentials,
    ) -> Result<WalletResponse, RiotApiError> {
        self.get_valorant_json(
            wallet_url(credentials.shard, &credentials.puuid),
            credentials,
        )
        .await
    }

    pub async fn player_loadout(
        &self,
        credentials: &ApiCredentials,
    ) -> Result<PlayerLoadoutResponse, RiotApiError> {
        self.get_valorant_json(
            player_loadout_url(credentials.shard, &credentials.puuid),
            credentials,
        )
        .await
    }

    pub async fn account_xp(
        &self,
        credentials: &ApiCredentials,
    ) -> Result<AccountXpResponse, RiotApiError> {
        self.get_valorant_json(
            account_xp_url(credentials.shard, &credentials.puuid),
            credentials,
        )
        .await
    }

    /// Any player's competitive history, looked up with this account's credentials.
    pub async fn player_mmr(
        &self,
        credentials: &ApiCredentials,
        puuid: &str,
    ) -> Result<PlayerMmrResponse, RiotApiError> {
        self.get_valorant_json(player_mmr_url(credentials.shard, puuid), credentials)
            .await
    }

    pub async fn player_penalties(
        &self,
        credentials: &ApiCredentials,
    ) -> Result<PlayerPenaltiesResponse, RiotApiError> {
        self.get_valorant_json(player_penalties_url(credentials.shard), credentials)
            .await
    }

    pub async fn contracts(
        &self,
        credentials: &ApiCredentials,
    ) -> Result<ContractsResponse, RiotApiError> {
        self.get_valorant_json(
            contracts_url(credentials.shard, &credentials.puuid),
            credentials,
        )
        .await
    }

    pub async fn game_content(
        &self,
        credentials: &ApiCredentials,
    ) -> Result<GameContentResponse, RiotApiError> {
        self.get_valorant_json(content_url(credentials.shard), credentials)
            .await
    }

    async fn get_valorant_json<T>(
        &self,
        url: String,
        credentials: &ApiCredentials,
    ) -> Result<T, RiotApiError>
    where
        T: DeserializeOwned,
    {
        credentials.validate()?;

        self.client
            .get(url)
            .headers(valorant_headers(credentials)?)
            .send()
            .await?
            .error_for_status()?
            .json()
            .await
            .map_err(RiotApiError::Http)
    }

    async fn post_valorant_json<T>(
        &self,
        url: String,
        credentials: &ApiCredentials,
    ) -> Result<T, RiotApiError>
    where
        T: DeserializeOwned,
    {
        credentials.validate()?;

        self.client
            .post(url)
            .headers(valorant_headers(credentials)?)
            .json(&serde_json::json!({}))
            .send()
            .await?
            .error_for_status()?
            .json()
            .await
            .map_err(RiotApiError::Http)
    }

    /// The match the player is in, or `None` when they aren't in one.
    pub async fn current_game_player(
        &self,
        credentials: &ApiCredentials,
        region: ValorantRegion,
    ) -> Result<Option<GamePlayerResponse>, RiotApiError> {
        self.get_valorant_json_or_missing(
            current_game_player_url(region, credentials.shard, &credentials.puuid),
            credentials,
        )
        .await
    }

    /// The agent select the player is in, or `None` when they aren't in one.
    pub async fn pregame_player(
        &self,
        credentials: &ApiCredentials,
        region: ValorantRegion,
    ) -> Result<Option<GamePlayerResponse>, RiotApiError> {
        self.get_valorant_json_or_missing(
            pregame_player_url(region, credentials.shard, &credentials.puuid),
            credentials,
        )
        .await
    }

    /// `Some` when the player is in a party, which means VALORANT is open.
    pub async fn party_player(
        &self,
        credentials: &ApiCredentials,
        region: ValorantRegion,
    ) -> Result<Option<IgnoredAny>, RiotApiError> {
        self.get_valorant_json_or_missing(
            party_player_url(region, credentials.shard, &credentials.puuid),
            credentials,
        )
        .await
    }

    pub async fn core_game_match(
        &self,
        credentials: &ApiCredentials,
        region: ValorantRegion,
        match_id: &str,
    ) -> Result<CoreGameMatchResponse, RiotApiError> {
        self.get_valorant_json(
            current_game_match_url(region, credentials.shard, match_id),
            credentials,
        )
        .await
    }

    pub async fn core_game_loadouts(
        &self,
        credentials: &ApiCredentials,
        region: ValorantRegion,
        match_id: &str,
    ) -> Result<CoreGameLoadoutsResponse, RiotApiError> {
        self.get_valorant_json(
            current_game_loadouts_url(region, credentials.shard, match_id),
            credentials,
        )
        .await
    }

    pub async fn pregame_match(
        &self,
        credentials: &ApiCredentials,
        region: ValorantRegion,
        match_id: &str,
    ) -> Result<PregameMatchResponse, RiotApiError> {
        self.get_valorant_json(
            pregame_match_url(region, credentials.shard, match_id),
            credentials,
        )
        .await
    }

    pub async fn pregame_loadouts(
        &self,
        credentials: &ApiCredentials,
        region: ValorantRegion,
        match_id: &str,
    ) -> Result<PregameLoadoutsResponse, RiotApiError> {
        self.get_valorant_json(
            pregame_loadouts_url(region, credentials.shard, match_id),
            credentials,
        )
        .await
    }

    /// Riot IDs for many players in one request.
    pub async fn player_names(
        &self,
        credentials: &ApiCredentials,
        puuids: &[String],
    ) -> Result<Vec<NameServiceEntry>, RiotApiError> {
        credentials.validate()?;

        self.client
            .put(name_service_url(credentials.shard))
            .headers(valorant_headers(credentials)?)
            .json(puuids)
            .send()
            .await?
            .error_for_status()?
            .json()
            .await
            .map_err(RiotApiError::Http)
    }

    async fn get_valorant_json_or_missing<T>(
        &self,
        url: String,
        credentials: &ApiCredentials,
    ) -> Result<Option<T>, RiotApiError>
    where
        T: DeserializeOwned,
    {
        credentials.validate()?;

        let response = self
            .client
            .get(url)
            .headers(valorant_headers(credentials)?)
            .send()
            .await?;

        if response.status() == StatusCode::NOT_FOUND {
            return Ok(None);
        }

        response
            .error_for_status()?
            .json()
            .await
            .map(Some)
            .map_err(RiotApiError::Http)
    }
}

pub fn valorant_headers(
    credentials: &ApiCredentials,
) -> Result<reqwest::header::HeaderMap, RiotApiError> {
    credentials.validate()?;

    let mut headers = reqwest::header::HeaderMap::new();
    headers.insert(
        AUTHORIZATION,
        format!("Bearer {}", credentials.access_token).parse()?,
    );
    headers.insert(HEADER_CLIENT_PLATFORM, CLIENT_PLATFORM.parse()?);
    headers.insert(HEADER_CLIENT_VERSION, credentials.client_version.parse()?);
    headers.insert(HEADER_ENTITLEMENTS, credentials.entitlements_token.parse()?);

    Ok(headers)
}

#[derive(Debug, Error)]
pub enum RiotApiError {
    #[error("missing required Riot API field: {0}")]
    MissingField(&'static str),
    #[error("invalid header value: {0}")]
    Header(#[from] reqwest::header::InvalidHeaderValue),
    #[error(
        "Riot API HTTP error: {}",
        platform::http_error::format_reqwest_error(.0)
    )]
    Http(#[from] reqwest::Error),
    #[error("could not set up the Riot HTTP client: {0}")]
    ClientSetup(String),
}

#[cfg(test)]
mod tests {
    use super::*;

    fn credentials() -> ApiCredentials {
        ApiCredentials {
            access_token: "access".to_string(),
            entitlements_token: "entitlement".to_string(),
            client_version: "release-10.00-shipping-1-123456".to_string(),
            shard: Shard::Na,
            puuid: "puuid".to_string(),
        }
    }

    #[test]
    fn validation_rejects_missing_client_version() {
        let mut credentials = credentials();
        credentials.client_version.clear();

        let err = credentials.validate().expect_err("missing version");

        assert!(matches!(err, RiotApiError::MissingField("client version")));
    }

    #[test]
    fn valorant_headers_include_required_client_headers() {
        let headers = valorant_headers(&credentials()).expect("headers");

        assert_eq!(headers[HEADER_CLIENT_PLATFORM], CLIENT_PLATFORM);
        assert_eq!(
            headers[HEADER_CLIENT_VERSION],
            "release-10.00-shipping-1-123456"
        );
        assert_eq!(headers[HEADER_ENTITLEMENTS], "entitlement");
        assert_eq!(headers[AUTHORIZATION], "Bearer access");
    }
}
