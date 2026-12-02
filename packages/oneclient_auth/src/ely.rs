//! Ely.by accounts sign in against its Yggdrasil-compatible auth server
//! <https://docs.ely.by/en/minecraft-auth.html>. The game reaches Ely.by's
//! session and skin servers through authlib-injector, so this only covers the
//! launcher side: getting and renewing the access token.

use base64::Engine;
use chrono::{DateTime, Duration, TimeZone, Utc};
use serde::Deserialize;
use serde_json::json;
use uuid::Uuid;

use crate::data::{AccountKind, MinecraftAccount};
use crate::error::{AuthError, AuthResult};

pub const ELY_AUTH_SERVER: &str = "https://authserver.ely.by";

/// Used only when the token carries no readable `exp`, so the launcher still
/// renews it eventually
const FALLBACK_TOKEN_LIFETIME: Duration = Duration::hours(24);

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct TokenResponse {
    access_token: String,
    selected_profile: Option<Profile>,
}

#[derive(Deserialize)]
struct Profile {
    id: String,
    name: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ErrorResponse {
    error: Option<String>,
    error_message: Option<String>,
}

/// `login` is the Ely.by username or e-mail. Accounts with two-factor auth
/// answer `ElyByTwoFactorRequired` until `totp` is passed; Ely.by takes the
/// code appended to the password.
pub async fn authenticate(
    http: &reqwest::Client,
    base: &str,
    login: &str,
    password: &str,
    totp: Option<&str>,
    client_token: &str,
) -> AuthResult<MinecraftAccount> {
    let password = match totp.map(str::trim).filter(|code| !code.is_empty()) {
        Some(code) => format!("{password}:{code}"),
        None => password.to_string(),
    };
    let body = json!({
        "username": login.trim(),
        "password": password,
        "clientToken": client_token,
        "requestUser": true,
    });

    let tokens = post(http, &format!("{base}/auth/authenticate"), &body)
        .await
        .map_err(|failure| match failure {
            Failure::Rejected(message) if message.to_lowercase().contains("two factor") => {
                AuthError::ElyByTwoFactorRequired
            }
            Failure::Rejected(_) => AuthError::ElyByInvalidCredentials,
            Failure::Other(message) => AuthError::ElyBy(message),
        })?;

    let profile = tokens.selected_profile.ok_or_else(|| {
        AuthError::ElyBy("this Ely.by account has no Minecraft profile".into())
    })?;
    let id = Uuid::parse_str(&profile.id)
        .map_err(|_| AuthError::ElyBy(format!("unexpected profile id {:?}", profile.id)))?;

    Ok(MinecraftAccount {
        id,
        username: profile.name,
        expires: token_expiry(&tokens.access_token),
        access_token: tokens.access_token,
        refresh_token: client_token.to_string(),
        kind: AccountKind::ElyBy,
        signed_out: false,
    })
}

/// A rejected refresh means the user has to type the password again
pub async fn refresh(
    http: &reqwest::Client,
    base: &str,
    account: &MinecraftAccount,
) -> AuthResult<MinecraftAccount> {
    let body = json!({
        "accessToken": account.access_token,
        "clientToken": account.refresh_token,
        "requestUser": true,
    });

    let tokens = post(http, &format!("{base}/auth/refresh"), &body)
        .await
        .map_err(|failure| match failure {
            Failure::Rejected(_) => AuthError::ElyBySessionExpired {
                username: account.username.clone(),
            },
            Failure::Other(message) => AuthError::ElyBy(message),
        })?;

    let mut refreshed = account.clone();
    if let Some(profile) = tokens.selected_profile {
        refreshed.username = profile.name;
    }
    refreshed.expires = token_expiry(&tokens.access_token);
    refreshed.access_token = tokens.access_token;
    refreshed.signed_out = false;
    Ok(refreshed)
}

enum Failure {
    /// Ely.by answered and refused the credentials or token
    Rejected(String),
    Other(String),
}

async fn post(
    http: &reqwest::Client,
    url: &str,
    body: &serde_json::Value,
) -> Result<TokenResponse, Failure> {
    let response = http
        .post(url)
        .json(body)
        .send()
        .await
        .map_err(|err| Failure::Other(format!("could not reach Ely.by ({err})")))?;
    let status = response.status();
    let text = response
        .text()
        .await
        .map_err(|err| Failure::Other(err.to_string()))?;

    if status.is_success() {
        return serde_json::from_str(&text)
            .map_err(|err| Failure::Other(format!("unexpected response from Ely.by ({err})")));
    }

    let error: Option<ErrorResponse> = serde_json::from_str(&text).ok();
    let message = error
        .as_ref()
        .and_then(|e| e.error_message.clone().or_else(|| e.error.clone()))
        .unwrap_or_else(|| format!("HTTP {status}"));
    let forbidden = error
        .as_ref()
        .and_then(|e| e.error.as_deref())
        .is_some_and(|kind| kind == "ForbiddenOperationException");

    if forbidden || status == reqwest::StatusCode::UNAUTHORIZED {
        Err(Failure::Rejected(message))
    } else {
        Err(Failure::Other(message))
    }
}

/// Ely.by access tokens are JWTs; their `exp` claim says when to renew
fn token_expiry(token: &str) -> DateTime<Utc> {
    token
        .split('.')
        .nth(1)
        .and_then(|payload| {
            base64::engine::general_purpose::URL_SAFE_NO_PAD
                .decode(payload.trim_end_matches('='))
                .ok()
        })
        .and_then(|json| serde_json::from_slice::<serde_json::Value>(&json).ok())
        .and_then(|claims| claims.get("exp").and_then(serde_json::Value::as_i64))
        .and_then(|exp| Utc.timestamp_opt(exp, 0).single())
        .unwrap_or_else(|| Utc::now() + FALLBACK_TOKEN_LIFETIME)
}
