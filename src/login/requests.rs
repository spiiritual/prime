use std::collections::HashMap;

use reqwest::StatusCode;
use reqwest::header::{ACCEPT, CONTENT_TYPE, USER_AGENT};
use serde::Deserialize;
use thiserror::Error;
use time::OffsetDateTime;
use url::Url;

use crate::login::AuthSession;
use crate::riot::auth::jwt_subject;
use crate::riot::client::{RiotApi, RiotApiError};
use crate::riot::endpoints::{ENTITLEMENTS_URL, PLAYER_INFO_URL, RIOT_GEO_URL};
use crate::riot::models::{EntitlementResponse, PlayerInfoResponse, RiotGeoResponse};

const RIOT_TOKEN_URL: &str = "https://auth.riotgames.com/token";
const RIOT_CLIENT_USER_AGENT: &str =
    "RiotClient/139.0.8.4969 rso-auth (Windows;10;;Professional, x64)";

#[derive(Clone, Eq, PartialEq)]
pub struct RedirectTokens {
    pub access_token: String,
    pub id_token: Option<String>,
    pub token_type: String,
    pub expires_in_seconds: Option<i64>,
    pub scope: Option<String>,
}

impl std::fmt::Debug for RedirectTokens {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RedirectTokens")
            .field("access_token", &"<redacted>")
            .field("id_token", &self.id_token.as_ref().map(|_| "<redacted>"))
            .field("token_type", &self.token_type)
            .field("expires_in_seconds", &self.expires_in_seconds)
            .field("scope", &self.scope)
            .finish()
    }
}

impl RedirectTokens {
    pub fn into_session(self) -> AuthSession {
        AuthSession::new(
            self.access_token,
            self.id_token,
            None,
            self.token_type,
            self.expires_in_seconds,
            OffsetDateTime::now_utc().unix_timestamp(),
        )
    }

    /// The Riot account (PUUID) the tokens were issued for, read locally from the JWT claims.
    pub fn subject(&self) -> Option<String> {
        jwt_subject(&self.access_token).or_else(|| self.id_token.as_deref().and_then(jwt_subject))
    }
}

pub fn parse_redirect_tokens(redirect_url: &str) -> Result<RedirectTokens, AuthParseError> {
    let url = Url::parse(redirect_url).map_err(AuthParseError::InvalidUrl)?;
    let values = parse_pairs(url.fragment().unwrap_or_default())
        .into_iter()
        .chain(parse_pairs(url.query().unwrap_or_default()))
        .collect::<HashMap<_, _>>();

    let access_token = values
        .get("access_token")
        .filter(|value| !value.is_empty())
        .cloned()
        .ok_or(AuthParseError::MissingAccessToken)?;

    let expires_in_seconds = values
        .get("expires_in")
        .map(|value| value.parse::<i64>())
        .transpose()
        .map_err(|_| AuthParseError::InvalidExpiresIn)?;

    Ok(RedirectTokens {
        access_token,
        id_token: values
            .get("id_token")
            .filter(|value| !value.is_empty())
            .cloned(),
        token_type: values
            .get("token_type")
            .filter(|value| !value.is_empty())
            .cloned()
            .unwrap_or_else(|| "Bearer".to_string()),
        expires_in_seconds,
        scope: values
            .get("scope")
            .filter(|value| !value.is_empty())
            .cloned(),
    })
}

fn parse_pairs(input: &str) -> Vec<(String, String)> {
    url::form_urlencoded::parse(input.as_bytes())
        .into_owned()
        .collect()
}

#[derive(Debug, Error)]
pub enum AuthParseError {
    #[error("invalid redirect URL: {0}")]
    InvalidUrl(url::ParseError),
    #[error("redirect URL did not include an access_token")]
    MissingAccessToken,
    #[error("redirect URL expires_in value was not an integer")]
    InvalidExpiresIn,
}

#[derive(Clone, Eq, PartialEq)]
pub struct RefreshTokenReauth {
    pub tokens: RedirectTokens,
    /// A replacement refresh token, when Riot rotates it during the exchange.
    pub refresh_token: Option<String>,
}

impl std::fmt::Debug for RefreshTokenReauth {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RefreshTokenReauth")
            .field("tokens", &"<redacted>")
            .field(
                "refresh_token",
                &self.refresh_token.as_ref().map(|_| "<redacted>"),
            )
            .finish()
    }
}

/// Exchanges the remembered Riot Client refresh token for fresh access and ID tokens.
pub async fn refresh_token_reauth(
    api: &RiotApi,
    refresh_token: &str,
) -> Result<RefreshTokenReauth, SignInError> {
    let response = api
        .http()
        .post(RIOT_TOKEN_URL)
        .header(ACCEPT, "application/json")
        .header(CONTENT_TYPE, "application/x-www-form-urlencoded")
        .header(USER_AGENT, RIOT_CLIENT_USER_AGENT)
        .body(refresh_token_request_body(refresh_token))
        .send()
        .await?;

    if matches!(
        response.status(),
        StatusCode::BAD_REQUEST | StatusCode::UNAUTHORIZED
    ) {
        let body = response.text().await.unwrap_or_default();
        return Err(SignInError::RefreshTokenRejected(refresh_token_error_code(
            &body,
        )));
    }

    let body = response.error_for_status()?.text().await?;
    parse_refresh_token_response(&body)
}

pub async fn entitlement(
    api: &RiotApi,
    access_token: &str,
) -> Result<EntitlementResponse, SignInError> {
    api.http()
        .post(ENTITLEMENTS_URL)
        .header(CONTENT_TYPE, "application/json")
        .bearer_auth(access_token)
        .json(&serde_json::json!({}))
        .send()
        .await?
        .error_for_status()?
        .json()
        .await
        .map_err(SignInError::from)
}

pub async fn player_info(
    api: &RiotApi,
    access_token: &str,
) -> Result<PlayerInfoResponse, SignInError> {
    api.http()
        .get(PLAYER_INFO_URL)
        .bearer_auth(access_token)
        .send()
        .await?
        .error_for_status()?
        .json()
        .await
        .map_err(SignInError::from)
}

pub async fn riot_geo(
    api: &RiotApi,
    access_token: &str,
    id_token: &str,
) -> Result<RiotGeoResponse, SignInError> {
    api.http()
        .put(RIOT_GEO_URL)
        .bearer_auth(access_token)
        .json(&serde_json::json!({ "id_token": id_token }))
        .send()
        .await?
        .error_for_status()?
        .json()
        .await
        .map_err(SignInError::from)
}

fn refresh_token_request_body(refresh_token: &str) -> String {
    url::form_urlencoded::Serializer::new(String::new())
        .append_pair("grant_type", "refresh_token")
        .append_pair("refresh_token", refresh_token)
        .append_pair("client_id", "riot-client")
        .finish()
}

#[derive(Deserialize)]
struct RiotTokenResponse {
    access_token: Option<String>,
    id_token: Option<String>,
    token_type: Option<String>,
    expires_in: Option<i64>,
    scope: Option<String>,
    refresh_token: Option<String>,
}

/// Riot's OAuth error code from a rejected token request, such as `invalid_grant`.
fn refresh_token_error_code(body: &str) -> String {
    #[derive(Deserialize)]
    struct TokenError {
        error: Option<String>,
    }

    serde_json::from_str::<TokenError>(body)
        .ok()
        .and_then(|response| response.error)
        .map(|code| code.trim().to_string())
        .filter(|code| !code.is_empty())
        .unwrap_or_else(|| "no reason given".to_string())
}

fn parse_refresh_token_response(body: &str) -> Result<RefreshTokenReauth, SignInError> {
    let response: RiotTokenResponse = serde_json::from_str(body)?;
    let access_token = response
        .access_token
        .filter(|token| !token.trim().is_empty())
        .ok_or_else(|| SignInError::RefreshTokenRejected(refresh_token_error_code(body)))?;
    let non_empty = |value: Option<String>| value.filter(|value| !value.trim().is_empty());

    Ok(RefreshTokenReauth {
        tokens: RedirectTokens {
            access_token,
            id_token: non_empty(response.id_token),
            token_type: non_empty(response.token_type).unwrap_or_else(|| "Bearer".to_string()),
            expires_in_seconds: response.expires_in,
            scope: non_empty(response.scope),
        },
        refresh_token: non_empty(response.refresh_token),
    })
}

#[derive(Debug, Error)]
pub enum SignInError {
    /// Riot refused the saved login's refresh token, with its OAuth error code. Riot does this
    /// when the account is signed out somewhere else, its password changes or the login expires.
    #[error(
        "Riot signed out this account's saved login ({0}). This happens when the account is \
         signed out somewhere else, its password changes or the login expires; re-capture this \
         account's login"
    )]
    RefreshTokenRejected(String),
    #[error("Riot token response was not valid JSON: {0}")]
    AuthResponseJson(#[from] serde_json::Error),
    #[error(transparent)]
    Riot(#[from] RiotApiError),
}

impl From<reqwest::Error> for SignInError {
    fn from(error: reqwest::Error) -> Self {
        Self::Riot(RiotApiError::Http(error))
    }
}

#[cfg(test)]
mod tests {
    use base64::Engine;
    use base64::engine::general_purpose::URL_SAFE_NO_PAD;

    use super::*;

    #[test]
    fn parses_tokens_from_redirect_fragment() {
        let tokens = parse_redirect_tokens(
            "https://playvalorant.com/opt_in#access_token=abc&id_token=id&expires_in=3600&token_type=Bearer&scope=account%20openid",
        )
        .expect("tokens");

        assert_eq!(tokens.access_token, "abc");
        assert_eq!(tokens.id_token.as_deref(), Some("id"));
        assert_eq!(tokens.expires_in_seconds, Some(3600));
        assert_eq!(tokens.scope.as_deref(), Some("account openid"));
    }

    fn jwt_with_subject(subject: &str) -> String {
        let claims = URL_SAFE_NO_PAD.encode(format!(r#"{{"sub":"{subject}"}}"#));
        format!("header.{claims}.signature")
    }

    #[test]
    fn redirect_tokens_name_their_riot_account() {
        let access_token = jwt_with_subject("puuid-a");
        let tokens = parse_redirect_tokens(&format!(
            "https://playvalorant.com/opt_in#access_token={access_token}"
        ))
        .expect("tokens");

        assert_eq!(tokens.subject().as_deref(), Some("puuid-a"));
    }

    #[test]
    fn redirect_tokens_fall_back_to_the_id_token_subject() {
        let id_token = jwt_with_subject("puuid-b");
        let tokens = parse_redirect_tokens(&format!(
            "https://playvalorant.com/opt_in#access_token=opaque&id_token={id_token}"
        ))
        .expect("tokens");

        assert_eq!(tokens.subject().as_deref(), Some("puuid-b"));
    }

    #[test]
    fn rejects_redirect_without_access_token() {
        let err = parse_redirect_tokens("https://playvalorant.com/opt_in#id_token=id")
            .expect_err("missing token");

        assert!(matches!(err, AuthParseError::MissingAccessToken));
    }

    #[test]
    fn parses_refresh_token_response() {
        let reauth = parse_refresh_token_response(
            r#"{
                "access_token": "access",
                "expires_in": 3600,
                "id_token": "id",
                "prm_hints": {},
                "refresh_token": "rotated-refresh",
                "scope": "openid account",
                "token_type": "Bearer"
            }"#,
        )
        .expect("tokens");

        assert_eq!(reauth.tokens.access_token, "access");
        assert_eq!(reauth.tokens.id_token.as_deref(), Some("id"));
        assert_eq!(reauth.tokens.token_type, "Bearer");
        assert_eq!(reauth.tokens.expires_in_seconds, Some(3600));
        assert_eq!(reauth.tokens.scope.as_deref(), Some("openid account"));
        assert_eq!(reauth.refresh_token.as_deref(), Some("rotated-refresh"));
    }

    #[test]
    fn rejects_refresh_token_response_without_access_token() {
        let err = parse_refresh_token_response(r#"{"error":"invalid_grant"}"#)
            .expect_err("missing access token");

        assert!(matches!(err, SignInError::RefreshTokenRejected(code) if code == "invalid_grant"));
    }

    #[test]
    fn refresh_token_error_code_reads_riots_reason() {
        assert_eq!(
            refresh_token_error_code(r#"{"error":"invalid_grant","error_description":""}"#),
            "invalid_grant"
        );
        assert_eq!(refresh_token_error_code("not json"), "no reason given");
        assert_eq!(
            refresh_token_error_code(r#"{"error":""}"#),
            "no reason given"
        );
    }

    #[test]
    fn refresh_token_request_body_is_form_encoded() {
        assert_eq!(
            refresh_token_request_body("a+b/c="),
            "grant_type=refresh_token&refresh_token=a%2Bb%2Fc%3D&client_id=riot-client"
        );
    }
}
