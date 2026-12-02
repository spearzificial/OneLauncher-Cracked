use std::sync::{Arc, Mutex};

use base64::Engine;
use chrono::{TimeZone, Utc};
use oneclient_auth::{AccountKind, AuthError, ely};
use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use uuid::Uuid;

type Handler = dyn Fn(&str, &Value) -> (u16, Value) + Send + Sync;

/// Minimal stand-in for authserver.ely.by: answers each POST with the handler's
/// status and JSON and records the requests it saw
struct MockElyServer {
    base: String,
    seen: Arc<Mutex<Vec<(String, Value)>>>,
}

impl MockElyServer {
    async fn start(handler: impl Fn(&str, &Value) -> (u16, Value) + Send + Sync + 'static) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let seen = Arc::new(Mutex::new(Vec::new()));
        let handler: Arc<Handler> = Arc::new(handler);
        let log = seen.clone();
        tokio::spawn(async move {
            loop {
                let Ok((mut stream, _)) = listener.accept().await else { return };
                let handler = handler.clone();
                let log = log.clone();
                tokio::spawn(async move {
                    let mut buf = Vec::new();
                    let mut chunk = [0u8; 4096];
                    let (head_end, length) = loop {
                        let n = stream.read(&mut chunk).await.unwrap_or(0);
                        if n == 0 {
                            return;
                        }
                        buf.extend_from_slice(&chunk[..n]);
                        if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                            let head = String::from_utf8_lossy(&buf[..pos]).to_lowercase();
                            let length = head
                                .lines()
                                .find_map(|l| l.strip_prefix("content-length:"))
                                .and_then(|v| v.trim().parse::<usize>().ok())
                                .unwrap_or(0);
                            break (pos + 4, length);
                        }
                    };
                    while buf.len() < head_end + length {
                        let n = stream.read(&mut chunk).await.unwrap_or(0);
                        if n == 0 {
                            break;
                        }
                        buf.extend_from_slice(&chunk[..n]);
                    }
                    let head = String::from_utf8_lossy(&buf[..head_end]).to_string();
                    let path = head.split_whitespace().nth(1).unwrap_or("/").to_string();
                    let body: Value =
                        serde_json::from_slice(&buf[head_end..head_end + length]).unwrap_or(Value::Null);
                    log.lock().unwrap().push((path.clone(), body.clone()));
                    let (status, reply) = handler(&path, &body);
                    let reply = reply.to_string();
                    let response = format!(
                        "HTTP/1.1 {status} X\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{reply}",
                        reply.len()
                    );
                    let _ = stream.write_all(response.as_bytes()).await;
                    let _ = stream.shutdown().await;
                });
            }
        });
        Self { base, seen }
    }

    fn requests(&self) -> Vec<(String, Value)> {
        self.seen.lock().unwrap().clone()
    }
}

const PROFILE_ID: &str = "ffc8fdc95824509e8a57c99b940fb996";
const EXP: i64 = 2_000_000_000;

fn jwt(exp: i64) -> String {
    let engine = base64::engine::general_purpose::URL_SAFE_NO_PAD;
    format!(
        "{}.{}.sig",
        engine.encode(br#"{"alg":"HS256"}"#),
        engine.encode(json!({ "exp": exp, "sub": "ely|1" }).to_string())
    )
}

fn signed_in(token: &str, client_token: &Value) -> (u16, Value) {
    (
        200,
        json!({
            "accessToken": token,
            "clientToken": client_token,
            "selectedProfile": { "id": PROFILE_ID, "name": "ErickSkrauch" },
        }),
    )
}

fn forbidden(message: &str) -> (u16, Value) {
    (401, json!({ "error": "ForbiddenOperationException", "errorMessage": message }))
}

#[tokio::test]
async fn sign_in_returns_an_ely_by_account() {
    let server = MockElyServer::start(|path, body| match path {
        "/auth/authenticate" => signed_in(&jwt(EXP), &body["clientToken"]),
        _ => (404, json!({})),
    })
    .await;

    let account = ely::authenticate(&reqwest::Client::new(), &server.base, "erick@ely.by", "hunter2", None, "client-1")
        .await
        .unwrap();

    assert_eq!(account.kind, AccountKind::ElyBy);
    assert_eq!(account.id, Uuid::parse_str(PROFILE_ID).unwrap());
    assert_eq!(account.username, "ErickSkrauch");
    assert_eq!(account.access_token, jwt(EXP));
    // Ely.by refreshes a token against the client token it was issued to
    assert_eq!(account.refresh_token, "client-1");
    assert_eq!(account.expires, Utc.timestamp_opt(EXP, 0).unwrap());
    assert!(!account.signed_out);

    let requests = server.requests();
    assert_eq!(requests.len(), 1);
    let (path, body) = &requests[0];
    assert_eq!(path, "/auth/authenticate");
    assert_eq!(body["username"], "erick@ely.by");
    assert_eq!(body["password"], "hunter2");
    assert_eq!(body["clientToken"], "client-1");
}

#[tokio::test]
async fn two_factor_accounts_ask_for_a_code() {
    let server = MockElyServer::start(|_, _| forbidden("Account protected with two factor auth.")).await;

    let err = ely::authenticate(&reqwest::Client::new(), &server.base, "erick", "hunter2", None, "c")
        .await
        .unwrap_err();

    assert!(matches!(err, AuthError::ElyByTwoFactorRequired), "got {err:?}");
}

#[tokio::test]
async fn the_code_is_sent_after_the_password() {
    let server = MockElyServer::start(|_, body| {
        if body["password"] == "hunter2:123456" {
            signed_in(&jwt(EXP), &body["clientToken"])
        } else {
            forbidden("Account protected with two factor auth.")
        }
    })
    .await;

    let account = ely::authenticate(&reqwest::Client::new(), &server.base, "erick", "hunter2", Some(" 123456 "), "c")
        .await
        .unwrap();

    assert_eq!(account.username, "ErickSkrauch");
}

#[tokio::test]
async fn a_wrong_password_is_invalid_credentials() {
    let server = MockElyServer::start(|_, _| forbidden("Invalid credentials. Invalid email or password.")).await;

    let err = ely::authenticate(&reqwest::Client::new(), &server.base, "erick", "nope", None, "c")
        .await
        .unwrap_err();

    assert!(matches!(err, AuthError::ElyByInvalidCredentials), "got {err:?}");
}

#[tokio::test]
async fn refresh_swaps_in_the_new_token() {
    let server = MockElyServer::start(|path, body| match path {
        "/auth/refresh" => signed_in(&jwt(EXP + 3600), &body["clientToken"]),
        _ => (404, json!({})),
    })
    .await;
    let mut account = oneclient_auth::offline_account("ErickSkrauch".into());
    account.kind = AccountKind::ElyBy;
    account.access_token = jwt(EXP);
    account.refresh_token = "client-1".into();

    let refreshed = ely::refresh(&reqwest::Client::new(), &server.base, &account).await.unwrap();

    assert_eq!(refreshed.access_token, jwt(EXP + 3600));
    assert_eq!(refreshed.expires, Utc.timestamp_opt(EXP + 3600, 0).unwrap());
    assert_eq!(refreshed.refresh_token, "client-1");
    assert_eq!(refreshed.kind, AccountKind::ElyBy);
    let (_, body) = &server.requests()[0];
    assert_eq!(body["accessToken"], jwt(EXP));
    assert_eq!(body["clientToken"], "client-1");
}

#[tokio::test]
async fn a_rejected_refresh_means_signing_in_again() {
    let server = MockElyServer::start(|_, _| forbidden("Token expired.")).await;
    let mut account = oneclient_auth::offline_account("ErickSkrauch".into());
    account.kind = AccountKind::ElyBy;
    account.refresh_token = "client-1".into();

    let err = ely::refresh(&reqwest::Client::new(), &server.base, &account).await.unwrap_err();

    assert!(
        matches!(&err, AuthError::ElyBySessionExpired { username } if username == "ErickSkrauch"),
        "got {err:?}"
    );
}

#[test]
fn ely_by_accounts_are_stored_with_their_own_kind() {
    let mut account = oneclient_auth::offline_account("ErickSkrauch".into());
    account.kind = AccountKind::ElyBy;
    account.signed_out = true;

    let json = serde_json::to_value(&account).unwrap();
    assert_eq!(json["kind"], "ely_by");
    let back: oneclient_auth::MinecraftAccount = serde_json::from_value(json).unwrap();
    assert!(back.is_ely_by());
    assert!(!back.is_microsoft() && !back.is_offline());
    assert!(back.needs_sign_in());
}

fn isolate_launcher_dir() {
    oneclient_common::paths::set_launcher_dir(
        std::env::temp_dir().join(format!("oneclient-auth-ely-test-{}", Uuid::new_v4())),
    );
}

fn service(store: oneclient_auth::CredentialsStore, base: &str) -> oneclient_auth::AuthService {
    let (events, _rx) = oneclient_events::EventBus::channel();
    let net = oneclient_net::RequestClient::new(oneclient_net::NetConfig::default()).expect("net client");
    oneclient_auth::AuthService::with_store(store, net, events).with_ely_auth_server(base)
}

fn stored_ely_account(token: &str) -> oneclient_auth::MinecraftAccount {
    let mut account = oneclient_auth::offline_account("ErickSkrauch".into());
    account.id = Uuid::parse_str(PROFILE_ID).unwrap();
    account.kind = AccountKind::ElyBy;
    account.access_token = token.into();
    account.refresh_token = "client-1".into();
    account
}

#[tokio::test]
async fn the_first_ely_by_account_becomes_the_default() {
    isolate_launcher_dir();
    let server = MockElyServer::start(|_, body| signed_in(&jwt(EXP), &body["clientToken"])).await;
    let auth = service(oneclient_auth::CredentialsStore::default(), &server.base);

    let added = auth
        .add_ely_by_account("erick".into(), "hunter2".into(), None)
        .await
        .unwrap();

    assert_eq!(added.kind, AccountKind::ElyBy);
    assert!(!added.refresh_token.is_empty(), "a client token must be kept for refreshes");
    let default = auth.default_account().await.unwrap().unwrap();
    assert_eq!(default.id, added.id);
}

#[tokio::test]
async fn an_expired_ely_by_token_is_renewed_before_launch() {
    isolate_launcher_dir();
    let server = MockElyServer::start(|path, body| match path {
        "/auth/refresh" => signed_in(&jwt(EXP), &body["clientToken"]),
        _ => (404, json!({})),
    })
    .await;
    let mut stale = stored_ely_account("old-token");
    stale.expires = Utc::now() - chrono::Duration::hours(1);
    let mut store = oneclient_auth::CredentialsStore::default();
    store.commit_account(stale.clone()).await.unwrap();
    let auth = service(store, &server.base);

    let launched = auth.account_for_launch(stale.id).await.unwrap();

    assert_eq!(launched.access_token, jwt(EXP));
    assert_eq!(server.requests()[0].0, "/auth/refresh");
}

#[tokio::test]
async fn a_rejected_renewal_signs_out_but_still_launches() {
    isolate_launcher_dir();
    let server = MockElyServer::start(|_, _| forbidden("Token expired.")).await;
    let mut stale = stored_ely_account("old-token");
    stale.expires = Utc::now() - chrono::Duration::hours(1);
    let mut store = oneclient_auth::CredentialsStore::default();
    store.commit_account(stale.clone()).await.unwrap();
    let auth = service(store, &server.base);

    let launched = auth.account_for_launch(stale.id).await.unwrap();

    assert_eq!(launched.username, "ErickSkrauch");
    let listed = auth.list_accounts().await;
    assert!(listed.iter().any(|a| a.id == stale.id && a.needs_sign_in()));
}
