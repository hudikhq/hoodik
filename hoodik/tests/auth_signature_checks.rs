//! Signature login must apply the same email-activation and TOTP checks as
//! password login, after the signature has verified and the nonce is spent.
//! A retry therefore has to sign a fresh nonce.
//!
//! The 2FA gate is forced per request with `x-hoodik-test-signature-2fa`
//! (`on` or `off`). With no test header, `X-Hoodik-Client: web` is checked
//! immediately because that bundle can prompt. Every other client follows
//! the compiled minimum client version, which is still below 2.6.4, so a
//! shipped app that sends no token keeps working.

#[path = "./helpers.rs"]
mod helpers;

use actix_web::{cookie::Cookie, http::StatusCode, test};
use entity::{key_transitions, users, ActiveModelTrait, ActiveValue, ConnectionTrait, EntityTrait};
use hoodik::server;
use settings::{data::Users, factory::Factory};

const OTP_SECRET: &str = "I3VFM3JKMNDJCDH5BMBEEQAW6KJ6NOE3";
const GATE_HEADER: &str = "x-hoodik-test-signature-2fa";

fn current_otp() -> String {
    google_authenticator::GoogleAuthenticator::new()
        .get_code(OTP_SECRET, 0)
        .unwrap()
}

fn signed_body(fingerprint: &str, private_pem: &str, token: Option<&str>) -> serde_json::Value {
    let timestamp = chrono::Utc::now().timestamp();
    let nonce = entity::Uuid::new_v4().simple().to_string();
    let canonical = format!("{fingerprint}:{timestamp}:{nonce}");
    let signature = cryptfns::rsa::private::sign(&canonical, private_pem).unwrap();
    let mut body = serde_json::json!({
        "fingerprint": fingerprint,
        "signature": signature,
        "timestamp": timestamp,
        "nonce": nonce,
    });
    if let Some(token) = token {
        body["token"] = serde_json::json!(token);
    }
    body
}

/// Minute-bucket body: no timestamp, no nonce, no token. The signature covers
/// `{fingerprint}-{unix_minute}`.
fn legacy_body(fingerprint: &str, private_pem: &str) -> serde_json::Value {
    let nonce = auth::mock::generate_fingerprint_nonce(fingerprint);
    let signature = cryptfns::rsa::private::sign(&nonce, private_pem).unwrap();
    serde_json::json!({
        "fingerprint": fingerprint,
        "signature": signature,
    })
}

async fn set_activation(context: &context::Context, enforced: bool) {
    let mut settings = context.settings.inner().await.clone();
    settings.users = serde_json::from_value::<Users>(serde_json::json!({
        "quota_bytes": null,
        "allow_register": true,
        "enforce_email_activation": enforced,
        "email_whitelist": null,
        "email_blacklist": null
    }))
    .unwrap();
    context.settings.replace_inner(settings).await;
}

async fn set_secret<C: ConnectionTrait>(db: &C, user_id: entity::Uuid, secret: Option<String>) {
    users::ActiveModel {
        id: ActiveValue::Set(user_id),
        secret: ActiveValue::Set(secret),
        ..Default::default()
    }
    .update(db)
    .await
    .unwrap();
}

async fn set_verified<C: ConnectionTrait>(db: &C, user_id: entity::Uuid, verified: bool) {
    let value = verified.then(|| chrono::Utc::now().timestamp());
    users::ActiveModel {
        id: ActiveValue::Set(user_id),
        email_verified_at: ActiveValue::Set(value),
        ..Default::default()
    }
    .update(db)
    .await
    .unwrap();
}

struct Posted {
    status: StatusCode,
    message: String,
    session: Option<Cookie<'static>>,
    refresh: Option<Cookie<'static>>,
}

async fn post(
    app: &impl helpers::TestApp,
    body: &serde_json::Value,
    ip: &str,
    gate: Option<&str>,
    client: Option<&str>,
    cookies: &[Cookie<'static>],
    extra: &[(&str, &str)],
) -> Posted {
    let mut req = test::TestRequest::post()
        .uri("/api/auth/signature")
        .insert_header(("cf-connecting-ip", ip));
    if let Some(gate) = gate {
        req = req.insert_header((GATE_HEADER, gate));
    }
    if let Some(client) = client {
        req = req.insert_header(("x-hoodik-client", client));
    }
    for (name, value) in extra {
        req = req.insert_header((*name, *value));
    }
    for cookie in cookies {
        req = req.cookie(cookie.clone());
    }
    let resp = test::call_service(app, req.set_json(body).to_request()).await;
    let status = resp.status();
    let (session, refresh) = helpers::extract_cookies(resp.headers());
    let bytes = test::read_body(resp).await;
    let message = serde_json::from_slice::<serde_json::Value>(&bytes)
        .ok()
        .and_then(|v| {
            v.get("message")
                .and_then(|m| m.as_str())
                .map(str::to_string)
        })
        .unwrap_or_default();
    Posted {
        status,
        message,
        session,
        refresh,
    }
}

/// A second RSA key recorded as the user's old fingerprint, so login presents
/// a key the live `users` row no longer has.
async fn attach_old_rsa<C: ConnectionTrait>(
    db: &C,
    user_id: entity::Uuid,
    live_fingerprint: &str,
) -> (String, String) {
    let private = cryptfns::rsa::private::generate().unwrap();
    let private_pem = cryptfns::rsa::private::to_string(&private).unwrap();
    let public = cryptfns::rsa::public::from_private(&private).unwrap();
    let public_pem = cryptfns::rsa::public::to_string(&public).unwrap();
    let fingerprint = cryptfns::rsa::fingerprint(public).unwrap();
    let spki = cryptfns::identity::KeyType::Rsa
        .member_pubkey_der(&public_pem)
        .unwrap();
    let now = chrono::Utc::now().timestamp();

    key_transitions::Entity::insert(key_transitions::ActiveModel {
        id: ActiveValue::Set(entity::Uuid::new_v4()),
        user_id: ActiveValue::Set(user_id),
        old_fingerprint: ActiveValue::Set(fingerprint.clone()),
        old_key_spki: ActiveValue::Set(spki),
        old_key_type: ActiveValue::Set("rsa".to_string()),
        new_fingerprint: ActiveValue::Set(live_fingerprint.to_string()),
        new_identity_key_pem: ActiveValue::Set(public_pem.clone()),
        new_wrapping_key_pem: ActiveValue::Set(public_pem),
        old_signature: ActiveValue::Set(vec![1]),
        new_signature: ActiveValue::Set(vec![1]),
        issued_at: ActiveValue::Set(now),
        created_at: ActiveValue::Set(now),
    })
    .exec_without_returning(db)
    .await
    .unwrap();

    (fingerprint, private_pem)
}

fn assert_code(posted: &Posted, status: StatusCode, needle: &str) {
    assert_eq!(posted.status, status, "body message: {}", posted.message);
    assert!(
        posted.message.contains(needle),
        "expected message containing {needle}, got {}",
        posted.message
    );
}

#[actix_web::test]
async fn unactivated_account_is_refused_when_activation_is_enforced() {
    let context = context::Context::mock_sqlite().await;
    set_activation(&context, true).await;
    let app = test::init_service(server::app(context.clone())).await;
    let owner = helpers::seed_legacy_user(&context.db, "sig-inactive@example.com").await;
    set_verified(&context.db, owner.user_id, false).await;

    let posted = post(
        &app,
        &signed_body(&owner.rsa_fingerprint, &owner.rsa_private, None),
        "10.77.1.1",
        Some("off"),
        None,
        &[],
        &[],
    )
    .await;

    assert_code(&posted, StatusCode::UNAUTHORIZED, "inactive_account");
}

#[actix_web::test]
async fn activated_account_logs_in_when_activation_is_enforced() {
    let context = context::Context::mock_sqlite().await;
    set_activation(&context, true).await;
    let app = test::init_service(server::app(context.clone())).await;
    let owner = helpers::seed_legacy_user(&context.db, "sig-active@example.com").await;

    let posted = post(
        &app,
        &signed_body(&owner.rsa_fingerprint, &owner.rsa_private, None),
        "10.77.1.2",
        Some("off"),
        None,
        &[],
        &[],
    )
    .await;

    assert_eq!(posted.status, StatusCode::OK, "{}", posted.message);
    assert!(posted.session.is_some());
}

#[actix_web::test]
async fn unactivated_account_logs_in_when_activation_is_not_enforced() {
    let context = context::Context::mock_sqlite().await;
    set_activation(&context, false).await;
    let app = test::init_service(server::app(context.clone())).await;
    let owner = helpers::seed_legacy_user(&context.db, "sig-unenforced@example.com").await;
    set_verified(&context.db, owner.user_id, false).await;

    let posted = post(
        &app,
        &signed_body(&owner.rsa_fingerprint, &owner.rsa_private, None),
        "10.77.1.3",
        Some("off"),
        None,
        &[],
        &[],
    )
    .await;

    assert_eq!(posted.status, StatusCode::OK, "{}", posted.message);
}

#[actix_web::test]
async fn two_factor_without_token_or_session_asks_for_a_code() {
    let context = context::Context::mock_sqlite().await;
    let app = test::init_service(server::app(context.clone())).await;
    let owner = helpers::seed_legacy_user(&context.db, "sig-tfa-prompt@example.com").await;
    set_secret(&context.db, owner.user_id, Some(OTP_SECRET.to_string())).await;

    let posted = post(
        &app,
        &signed_body(&owner.rsa_fingerprint, &owner.rsa_private, None),
        "10.77.2.1",
        Some("on"),
        None,
        &[],
        &[],
    )
    .await;

    assert_code(&posted, StatusCode::UNAUTHORIZED, "two");
    assert!(posted.message.contains("two_factor_required"));
}

#[actix_web::test]
async fn two_factor_prompt_is_not_charged_to_the_rate_limit() {
    let context = context::Context::mock_sqlite().await;
    let app = test::init_service(server::app(context.clone())).await;
    let owner = helpers::seed_legacy_user(&context.db, "sig-tfa-free@example.com").await;
    set_secret(&context.db, owner.user_id, Some(OTP_SECRET.to_string())).await;

    // Identity lockout is 10 charged failures. Eleven uncharged prompts must
    // stay 401, not 429.
    for i in 0..11 {
        let posted = post(
            &app,
            &signed_body(&owner.rsa_fingerprint, &owner.rsa_private, None),
            "10.77.2.2",
            Some("on"),
            None,
            &[],
            &[],
        )
        .await;
        assert_code(&posted, StatusCode::UNAUTHORIZED, "two_factor_required");
        assert_ne!(
            posted.status,
            StatusCode::TOO_MANY_REQUESTS,
            "prompt {i} was charged"
        );
    }
}

#[actix_web::test]
async fn wrong_token_is_invalid_otp_and_is_charged() {
    let context = context::Context::mock_sqlite().await;
    let app = test::init_service(server::app(context.clone())).await;
    let owner = helpers::seed_legacy_user(&context.db, "sig-tfa-wrong@example.com").await;
    set_secret(&context.db, owner.user_id, Some(OTP_SECRET.to_string())).await;

    for _ in 0..10 {
        let posted = post(
            &app,
            &signed_body(&owner.rsa_fingerprint, &owner.rsa_private, Some("abcdef")),
            "10.77.2.3",
            Some("on"),
            None,
            &[],
            &[],
        )
        .await;
        assert_code(&posted, StatusCode::UNAUTHORIZED, "invalid_otp_token");
    }

    let posted = post(
        &app,
        &signed_body(&owner.rsa_fingerprint, &owner.rsa_private, Some("abcdef")),
        "10.77.2.3",
        Some("on"),
        None,
        &[],
        &[],
    )
    .await;
    assert_eq!(
        posted.status,
        StatusCode::TOO_MANY_REQUESTS,
        "{}",
        posted.message
    );
}

#[actix_web::test]
async fn right_token_logs_in() {
    let context = context::Context::mock_sqlite().await;
    let app = test::init_service(server::app(context.clone())).await;
    let owner = helpers::seed_legacy_user(&context.db, "sig-tfa-right@example.com").await;
    set_secret(&context.db, owner.user_id, Some(OTP_SECRET.to_string())).await;

    let posted = post(
        &app,
        &signed_body(
            &owner.rsa_fingerprint,
            &owner.rsa_private,
            Some(&current_otp()),
        ),
        "10.77.2.4",
        Some("on"),
        None,
        &[],
        &[],
    )
    .await;

    assert_eq!(posted.status, StatusCode::OK, "{}", posted.message);
}

#[actix_web::test]
async fn empty_token_is_treated_as_missing() {
    let context = context::Context::mock_sqlite().await;
    let app = test::init_service(server::app(context.clone())).await;
    let owner = helpers::seed_legacy_user(&context.db, "sig-tfa-empty@example.com").await;
    set_secret(&context.db, owner.user_id, Some(OTP_SECRET.to_string())).await;

    let posted = post(
        &app,
        &signed_body(&owner.rsa_fingerprint, &owner.rsa_private, Some("")),
        "10.77.2.5",
        Some("on"),
        None,
        &[],
        &[],
    )
    .await;

    assert_code(&posted, StatusCode::UNAUTHORIZED, "two_factor_required");
}

#[actix_web::test]
async fn same_user_session_cookie_skips_the_prompt() {
    let context = context::Context::mock_sqlite().await;
    let app = test::init_service(server::app(context.clone())).await;
    let owner = helpers::seed_legacy_user(&context.db, "sig-unlock-cookie@example.com").await;

    let first = post(
        &app,
        &signed_body(&owner.rsa_fingerprint, &owner.rsa_private, None),
        "10.77.3.1",
        Some("off"),
        None,
        &[],
        &[],
    )
    .await;
    assert_eq!(first.status, StatusCode::OK, "{}", first.message);
    let session = first.session.expect("session cookie");

    set_secret(&context.db, owner.user_id, Some(OTP_SECRET.to_string())).await;

    let posted = post(
        &app,
        &signed_body(&owner.rsa_fingerprint, &owner.rsa_private, None),
        "10.77.3.11",
        Some("on"),
        None,
        &[session],
        &[],
    )
    .await;

    assert_eq!(posted.status, StatusCode::OK, "{}", posted.message);
}

#[actix_web::test]
async fn expired_session_cookie_still_skips_the_prompt() {
    let mut context = context::Context::mock_sqlite().await;
    // The JWT is already expired when it is issued. The row is not logged out.
    context.config.auth.short_term_session_duration_seconds = -60;
    let app = test::init_service(server::app(context.clone())).await;
    let owner = helpers::seed_legacy_user(&context.db, "sig-unlock-expired@example.com").await;

    let first = post(
        &app,
        &signed_body(&owner.rsa_fingerprint, &owner.rsa_private, None),
        "10.77.3.2",
        Some("off"),
        None,
        &[],
        &[],
    )
    .await;
    assert_eq!(first.status, StatusCode::OK, "{}", first.message);
    let session = first.session.expect("session cookie");

    set_secret(&context.db, owner.user_id, Some(OTP_SECRET.to_string())).await;

    let posted = post(
        &app,
        &signed_body(&owner.rsa_fingerprint, &owner.rsa_private, None),
        "10.77.3.12",
        Some("on"),
        None,
        &[session],
        &[],
    )
    .await;

    assert_eq!(posted.status, StatusCode::OK, "{}", posted.message);
}

#[actix_web::test]
async fn refresh_header_of_the_same_user_skips_the_prompt() {
    let context = context::Context::mock_sqlite().await;
    let app = test::init_service(server::app(context.clone())).await;
    let owner = helpers::seed_legacy_user(&context.db, "sig-unlock-refresh@example.com").await;

    let first = post(
        &app,
        &signed_body(&owner.rsa_fingerprint, &owner.rsa_private, None),
        "10.77.3.3",
        Some("off"),
        None,
        &[],
        &[],
    )
    .await;
    assert_eq!(first.status, StatusCode::OK, "{}", first.message);
    let refresh = first.refresh.expect("refresh cookie").value().to_string();

    set_secret(&context.db, owner.user_id, Some(OTP_SECRET.to_string())).await;

    let posted = post(
        &app,
        &signed_body(&owner.rsa_fingerprint, &owner.rsa_private, None),
        "10.77.3.13",
        Some("on"),
        None,
        &[],
        &[("x-auth-refresh", refresh.as_str())],
    )
    .await;

    assert_eq!(posted.status, StatusCode::OK, "{}", posted.message);
}

#[actix_web::test]
async fn refresh_cookie_of_the_same_user_skips_the_prompt() {
    let context = context::Context::mock_sqlite().await;
    let app = test::init_service(server::app(context.clone())).await;
    let owner = helpers::seed_legacy_user(&context.db, "sig-unlock-rcookie@example.com").await;

    let first = post(
        &app,
        &signed_body(&owner.rsa_fingerprint, &owner.rsa_private, None),
        "10.77.3.7",
        Some("off"),
        None,
        &[],
        &[],
    )
    .await;
    assert_eq!(first.status, StatusCode::OK, "{}", first.message);
    let refresh = first.refresh.expect("refresh cookie");

    set_secret(&context.db, owner.user_id, Some(OTP_SECRET.to_string())).await;

    let posted = post(
        &app,
        &signed_body(&owner.rsa_fingerprint, &owner.rsa_private, None),
        "10.77.3.17",
        Some("on"),
        None,
        &[refresh],
        &[],
    )
    .await;

    assert_eq!(posted.status, StatusCode::OK, "{}", posted.message);
}

#[actix_web::test]
async fn bearer_jwt_of_the_same_user_skips_the_prompt() {
    let context = context::Context::mock_sqlite().await;
    let app = test::init_service(server::app(context.clone())).await;
    let owner = helpers::seed_legacy_user(&context.db, "sig-unlock-bearer@example.com").await;

    let first = post(
        &app,
        &signed_body(&owner.rsa_fingerprint, &owner.rsa_private, None),
        "10.77.3.6",
        Some("off"),
        None,
        &[],
        &[],
    )
    .await;
    assert_eq!(first.status, StatusCode::OK, "{}", first.message);
    let jwt = first.session.expect("session cookie").value().to_string();
    let bearer = format!("Bearer {jwt}");

    set_secret(&context.db, owner.user_id, Some(OTP_SECRET.to_string())).await;

    let posted = post(
        &app,
        &signed_body(&owner.rsa_fingerprint, &owner.rsa_private, None),
        "10.77.3.16",
        Some("on"),
        None,
        &[],
        &[("authorization", bearer.as_str())],
    )
    .await;

    assert_eq!(posted.status, StatusCode::OK, "{}", posted.message);
}

#[actix_web::test]
async fn another_users_session_does_not_skip_the_prompt() {
    let context = context::Context::mock_sqlite().await;
    let app = test::init_service(server::app(context.clone())).await;
    let owner = helpers::seed_legacy_user(&context.db, "sig-unlock-owner@example.com").await;
    let other = helpers::seed_legacy_user(&context.db, "sig-unlock-other@example.com").await;

    let other_login = post(
        &app,
        &signed_body(&other.rsa_fingerprint, &other.rsa_private, None),
        "10.77.3.4",
        Some("off"),
        None,
        &[],
        &[],
    )
    .await;
    assert_eq!(
        other_login.status,
        StatusCode::OK,
        "{}",
        other_login.message
    );
    let session = other_login.session.expect("other session");

    set_secret(&context.db, owner.user_id, Some(OTP_SECRET.to_string())).await;

    let posted = post(
        &app,
        &signed_body(&owner.rsa_fingerprint, &owner.rsa_private, None),
        "10.77.3.14",
        Some("on"),
        None,
        &[session],
        &[],
    )
    .await;

    assert_code(&posted, StatusCode::UNAUTHORIZED, "two_factor_required");
}

#[actix_web::test]
async fn logged_out_session_does_not_skip_the_prompt() {
    let context = context::Context::mock_sqlite().await;
    let app = test::init_service(server::app(context.clone())).await;
    let owner = helpers::seed_legacy_user(&context.db, "sig-unlock-logout@example.com").await;

    let first = post(
        &app,
        &signed_body(&owner.rsa_fingerprint, &owner.rsa_private, None),
        "10.77.3.5",
        Some("off"),
        None,
        &[],
        &[],
    )
    .await;
    assert_eq!(first.status, StatusCode::OK, "{}", first.message);
    let session = first.session.expect("session cookie");

    let logout = test::TestRequest::post()
        .uri("/api/auth/logout")
        .cookie(session.clone())
        .to_request();
    let logout = test::call_service(&app, logout).await;
    assert_eq!(logout.status(), StatusCode::NO_CONTENT);

    set_secret(&context.db, owner.user_id, Some(OTP_SECRET.to_string())).await;

    let posted = post(
        &app,
        &signed_body(&owner.rsa_fingerprint, &owner.rsa_private, None),
        "10.77.3.15",
        Some("on"),
        None,
        &[session],
        &[],
    )
    .await;

    assert_code(&posted, StatusCode::UNAUTHORIZED, "two_factor_required");
}

#[actix_web::test]
async fn wrong_token_fails_even_when_a_session_would_exempt() {
    let context = context::Context::mock_sqlite().await;
    let app = test::init_service(server::app(context.clone())).await;
    let owner = helpers::seed_legacy_user(&context.db, "sig-unlock-badcode@example.com").await;

    let first = post(
        &app,
        &signed_body(&owner.rsa_fingerprint, &owner.rsa_private, None),
        "10.77.3.8",
        Some("off"),
        None,
        &[],
        &[],
    )
    .await;
    assert_eq!(first.status, StatusCode::OK, "{}", first.message);
    let session = first.session.expect("session cookie");

    set_secret(&context.db, owner.user_id, Some(OTP_SECRET.to_string())).await;

    let posted = post(
        &app,
        &signed_body(&owner.rsa_fingerprint, &owner.rsa_private, Some("abcdef")),
        "10.77.3.18",
        Some("on"),
        None,
        &[session],
        &[],
    )
    .await;

    assert_code(&posted, StatusCode::UNAUTHORIZED, "invalid_otp_token");
}

#[actix_web::test]
async fn enforcement_off_allows_two_factor_user_without_a_token() {
    let context = context::Context::mock_sqlite().await;
    let app = test::init_service(server::app(context.clone())).await;
    let owner = helpers::seed_legacy_user(&context.db, "sig-legacy-ok@example.com").await;
    set_secret(&context.db, owner.user_id, Some(OTP_SECRET.to_string())).await;

    let posted = post(
        &app,
        &signed_body(&owner.rsa_fingerprint, &owner.rsa_private, None),
        "10.77.4.1",
        Some("off"),
        None,
        &[],
        &[],
    )
    .await;

    assert_eq!(posted.status, StatusCode::OK, "{}", posted.message);
}

#[actix_web::test]
async fn enforcement_off_still_rejects_a_wrong_token() {
    let context = context::Context::mock_sqlite().await;
    let app = test::init_service(server::app(context.clone())).await;
    let owner = helpers::seed_legacy_user(&context.db, "sig-legacy-bad@example.com").await;
    set_secret(&context.db, owner.user_id, Some(OTP_SECRET.to_string())).await;

    let posted = post(
        &app,
        &signed_body(&owner.rsa_fingerprint, &owner.rsa_private, Some("abcdef")),
        "10.77.4.2",
        Some("off"),
        None,
        &[],
        &[],
    )
    .await;

    assert_code(&posted, StatusCode::UNAUTHORIZED, "invalid_otp_token");
}

#[actix_web::test]
async fn no_override_keeps_todays_policy_off_for_a_shipped_client() {
    let context = context::Context::mock_sqlite().await;
    let app = test::init_service(server::app(context.clone())).await;
    let owner = helpers::seed_legacy_user(&context.db, "sig-shipped@example.com").await;
    set_secret(&context.db, owner.user_id, Some(OTP_SECRET.to_string())).await;

    for (ip, client) in [("10.77.8.2", Some("app/2.6.2")), ("10.77.8.3", None)] {
        let posted = post(
            &app,
            &signed_body(&owner.rsa_fingerprint, &owner.rsa_private, None),
            ip,
            None,
            client,
            &[],
            &[],
        )
        .await;
        assert_eq!(
            posted.status,
            StatusCode::OK,
            "client {client:?} message {}",
            posted.message
        );
    }
}

#[actix_web::test]
async fn web_client_is_asked_for_a_code_without_a_test_override() {
    let context = context::Context::mock_sqlite().await;
    let app = test::init_service(server::app(context.clone())).await;
    let owner = helpers::seed_legacy_user(&context.db, "sig-web-prompt@example.com").await;
    set_secret(&context.db, owner.user_id, Some(OTP_SECRET.to_string())).await;

    let posted = post(
        &app,
        &signed_body(&owner.rsa_fingerprint, &owner.rsa_private, None),
        "10.77.8.1",
        None,
        Some("web"),
        &[],
        &[],
    )
    .await;

    assert_code(&posted, StatusCode::UNAUTHORIZED, "two_factor_required");
}

#[actix_web::test]
async fn test_override_off_wins_over_the_web_client_header() {
    let context = context::Context::mock_sqlite().await;
    let app = test::init_service(server::app(context.clone())).await;
    let owner = helpers::seed_legacy_user(&context.db, "sig-web-off@example.com").await;
    set_secret(&context.db, owner.user_id, Some(OTP_SECRET.to_string())).await;

    let posted = post(
        &app,
        &signed_body(&owner.rsa_fingerprint, &owner.rsa_private, None),
        "10.77.8.4",
        Some("off"),
        Some("web"),
        &[],
        &[],
    )
    .await;

    assert_eq!(posted.status, StatusCode::OK, "{}", posted.message);
}

#[actix_web::test]
async fn legacy_minute_bucket_still_logs_in_a_non_two_factor_user() {
    let context = context::Context::mock_sqlite().await;
    let app = test::init_service(server::app(context.clone())).await;
    let owner = helpers::seed_legacy_user(&context.db, "sig-minute@example.com").await;

    let posted = post(
        &app,
        &legacy_body(&owner.rsa_fingerprint, &owner.rsa_private),
        "10.77.5.1",
        Some("on"),
        None,
        &[],
        &[],
    )
    .await;

    assert_eq!(posted.status, StatusCode::OK, "{}", posted.message);
}

#[actix_web::test]
async fn unknown_json_fields_stay_accepted() {
    let context = context::Context::mock_sqlite().await;
    let app = test::init_service(server::app(context.clone())).await;
    let owner = helpers::seed_legacy_user(&context.db, "sig-unknown@example.com").await;
    let mut body = signed_body(&owner.rsa_fingerprint, &owner.rsa_private, None);
    body["future_field"] = serde_json::json!("ignored");

    let posted = post(&app, &body, "10.77.5.2", Some("off"), None, &[], &[]).await;

    assert_eq!(posted.status, StatusCode::OK, "{}", posted.message);
}

#[actix_web::test]
async fn prompt_spends_the_nonce_so_the_same_body_is_a_replay() {
    let context = context::Context::mock_sqlite().await;
    let app = test::init_service(server::app(context.clone())).await;
    let owner = helpers::seed_legacy_user(&context.db, "sig-replay-prompt@example.com").await;
    set_secret(&context.db, owner.user_id, Some(OTP_SECRET.to_string())).await;
    let body = signed_body(&owner.rsa_fingerprint, &owner.rsa_private, None);

    let first = post(&app, &body, "10.77.7.1", Some("on"), None, &[], &[]).await;
    assert_code(&first, StatusCode::UNAUTHORIZED, "two_factor_required");

    let second = post(&app, &body, "10.77.7.1", Some("on"), None, &[], &[]).await;
    assert_code(&second, StatusCode::UNAUTHORIZED, "signature_replayed");
}

#[actix_web::test]
async fn old_fingerprint_without_a_token_asks_for_a_code() {
    let context = context::Context::mock_sqlite().await;
    let app = test::init_service(server::app(context.clone())).await;
    let owner = helpers::seed_legacy_user(&context.db, "sig-trans-prompt@example.com").await;
    set_secret(&context.db, owner.user_id, Some(OTP_SECRET.to_string())).await;
    let (old_fp, old_pem) =
        attach_old_rsa(&context.db, owner.user_id, &owner.rsa_fingerprint).await;

    let posted = post(
        &app,
        &signed_body(&old_fp, &old_pem, None),
        "10.77.6.1",
        Some("on"),
        None,
        &[],
        &[],
    )
    .await;

    assert_code(&posted, StatusCode::UNAUTHORIZED, "two_factor_required");
}

#[actix_web::test]
async fn old_fingerprint_with_the_right_token_logs_in() {
    let context = context::Context::mock_sqlite().await;
    let app = test::init_service(server::app(context.clone())).await;
    let owner = helpers::seed_legacy_user(&context.db, "sig-trans-ok@example.com").await;
    set_secret(&context.db, owner.user_id, Some(OTP_SECRET.to_string())).await;
    let (old_fp, old_pem) =
        attach_old_rsa(&context.db, owner.user_id, &owner.rsa_fingerprint).await;

    let posted = post(
        &app,
        &signed_body(&old_fp, &old_pem, Some(&current_otp())),
        "10.77.6.2",
        Some("on"),
        None,
        &[],
        &[],
    )
    .await;

    assert_eq!(posted.status, StatusCode::OK, "{}", posted.message);
}

#[actix_web::test]
async fn old_fingerprint_of_an_unactivated_account_is_inactive() {
    let context = context::Context::mock_sqlite().await;
    set_activation(&context, true).await;
    let app = test::init_service(server::app(context.clone())).await;
    let owner = helpers::seed_legacy_user(&context.db, "sig-trans-inactive@example.com").await;
    set_verified(&context.db, owner.user_id, false).await;
    let (old_fp, old_pem) =
        attach_old_rsa(&context.db, owner.user_id, &owner.rsa_fingerprint).await;

    let posted = post(
        &app,
        &signed_body(&old_fp, &old_pem, None),
        "10.77.6.3",
        Some("off"),
        None,
        &[],
        &[],
    )
    .await;

    assert_code(&posted, StatusCode::UNAUTHORIZED, "inactive_account");
}
