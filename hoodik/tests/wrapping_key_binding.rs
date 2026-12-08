//! Wrapping-key declaration: the owner can publish one, a bad signature is
//! refused, and a missing declaration stays off the JSON.

#[path = "./helpers.rs"]
mod helpers;

use actix_web::{http::StatusCode, test};
use entity::EntityTrait;
use hoodik::server;

struct CurveAccount {
    user_id: entity::Uuid,
    jwt: actix_web::cookie::Cookie<'static>,
    identity_private: String,
    identity_public: String,
    wrapping_public: String,
}

async fn register_curve(app: &impl helpers::TestApp, email: &str) -> CurveAccount {
    let identity_private = cryptfns::ed25519::private::generate().unwrap();
    let identity_public = cryptfns::ed25519::public::from_private(&identity_private).unwrap();
    let fingerprint = cryptfns::spki::fingerprint(&identity_public).unwrap();
    let wrapping_private = cryptfns::ecdh::private::generate().unwrap();
    let wrapping_public = cryptfns::ecdh::public::from_private(&wrapping_private).unwrap();

    let reg_start =
        cryptfns::opaque::client_registration_start(helpers::LEGACY_PASSWORD.as_bytes()).unwrap();
    let req = test::TestRequest::post()
        .uri("/api/auth/register/pake/start")
        .set_json(serde_json::json!({
            "email": email,
            "registration_request": reg_start.message
        }))
        .to_request();
    let body: serde_json::Value = test::read_body_json(test::call_service(app, req).await).await;
    let reg_finish = cryptfns::opaque::client_registration_finish(
        &reg_start.state,
        body["registration_response"].as_str().unwrap(),
        helpers::LEGACY_PASSWORD.as_bytes(),
    )
    .unwrap();
    let export_key = cryptfns::base64::decode(&reg_finish.export_key).unwrap();
    let kek = cryptfns::envelope::derive_kek(&export_key).unwrap();
    let envelope = cryptfns::envelope::seal(
        &kek,
        format!("v1|ed:{identity_private}|x:{wrapping_private}").as_bytes(),
    )
    .unwrap();

    let req = test::TestRequest::post()
        .uri("/api/auth/register")
        .set_json(serde_json::json!({
            "email": email,
            "pubkey": identity_public,
            "wrapping_pubkey": wrapping_public,
            "fingerprint": fingerprint,
            "key_type": "curve25519",
            "encrypted_private_key": envelope,
            "opaque_registration_upload": reg_finish.message,
        }))
        .to_request();
    let resp = test::call_service(app, req).await;
    assert_eq!(resp.status(), StatusCode::CREATED);
    let (jwt, _) = helpers::extract_cookies(resp.headers());
    let body: serde_json::Value = test::read_body_json(resp).await;
    assert!(body["user"].get("wrapping_key_binding").is_none());
    let user_id = entity::Uuid::parse_str(body["user"]["id"].as_str().unwrap()).unwrap();

    CurveAccount {
        user_id,
        jwt: jwt.expect("register response missing session cookie"),
        identity_private,
        identity_public,
        wrapping_public,
    }
}

fn declaration(account: &CurveAccount, issued_at: i64) -> (String, String) {
    let signature = cryptfns::binding::sign_binding(
        account.user_id.as_bytes(),
        &account.identity_public,
        &account.wrapping_public,
        cryptfns::binding::WRAP_ALG_X25519,
        issued_at,
        &account.identity_private,
    )
    .unwrap();
    let stored =
        cryptfns::binding::format_stored(issued_at, cryptfns::binding::WRAP_ALG_X25519, &signature)
            .unwrap();
    (signature, stored)
}

#[actix_web::test]
async fn declared_binding_is_stored_and_served() {
    let context = context::Context::mock_sqlite().await;
    let app = test::init_service(server::app(context.clone())).await;

    let alice = register_curve(&app, "alice@example.com").await;
    let bob = register_curve(&app, "bob@example.com").await;
    let (signature, stored) = declaration(&alice, 1_700_000_100);

    let req = test::TestRequest::post()
        .uri("/api/auth/wrapping-key-binding")
        .cookie(alice.jwt.clone())
        .set_json(serde_json::json!({
            "issued_at": 1_700_000_100_i64,
            "wrap_alg": "x25519",
            "signature": signature,
        }))
        .to_request();
    let resp = test::call_service(&app, req).await;
    assert_eq!(resp.status(), StatusCode::OK);
    let body: serde_json::Value = test::read_body_json(resp).await;
    assert_eq!(body["wrapping_key_binding"].as_str(), Some(stored.as_str()));

    let row = entity::users::Entity::find_by_id(alice.user_id)
        .one(&context.db)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(row.wrapping_key_binding.as_deref(), Some(stored.as_str()));

    let req = test::TestRequest::get()
        .uri("/api/users/discover?email=alice@example.com")
        .cookie(bob.jwt.clone())
        .to_request();
    let resp = test::call_service(&app, req).await;
    assert_eq!(resp.status(), StatusCode::OK);
    let discovered: serde_json::Value = test::read_body_json(resp).await;
    assert_eq!(
        discovered["wrapping_key_binding"].as_str(),
        Some(stored.as_str())
    );
    assert_eq!(
        discovered["wrapping_pubkey"].as_str(),
        Some(alice.wrapping_public.as_str())
    );

    let req = test::TestRequest::get()
        .uri("/api/users/discover?email=bob@example.com")
        .cookie(alice.jwt.clone())
        .to_request();
    let resp = test::call_service(&app, req).await;
    assert_eq!(resp.status(), StatusCode::OK);
    let discovered: serde_json::Value = test::read_body_json(resp).await;
    assert!(discovered.get("wrapping_key_binding").is_none());
}

#[actix_web::test]
async fn declared_binding_rejects_a_bad_signature() {
    let context = context::Context::mock_sqlite().await;
    let app = test::init_service(server::app(context.clone())).await;
    let alice = register_curve(&app, "alice@example.com").await;

    let other_private = cryptfns::ed25519::private::generate().unwrap();
    let other_public = cryptfns::ed25519::public::from_private(&other_private).unwrap();
    let signature = cryptfns::binding::sign_binding(
        alice.user_id.as_bytes(),
        &other_public,
        &alice.wrapping_public,
        cryptfns::binding::WRAP_ALG_X25519,
        1_700_000_100,
        &other_private,
    )
    .unwrap();

    let req = test::TestRequest::post()
        .uri("/api/auth/wrapping-key-binding")
        .cookie(alice.jwt.clone())
        .set_json(serde_json::json!({
            "issued_at": 1_700_000_100_i64,
            "wrap_alg": "x25519",
            "signature": signature,
        }))
        .to_request();
    let resp = test::call_service(&app, req).await;
    assert_eq!(resp.status(), StatusCode::UNPROCESSABLE_ENTITY);

    let req = test::TestRequest::post()
        .uri("/api/auth/wrapping-key-binding")
        .cookie(alice.jwt.clone())
        .set_json(serde_json::json!({
            "issued_at": 1_700_000_100_i64,
            "wrap_alg": "rsa",
            "signature": "aaaa",
        }))
        .to_request();
    let resp = test::call_service(&app, req).await;
    assert_eq!(resp.status(), StatusCode::UNPROCESSABLE_ENTITY);

    let row = entity::users::Entity::find_by_id(alice.user_id)
        .one(&context.db)
        .await
        .unwrap()
        .unwrap();
    assert!(row.wrapping_key_binding.is_none());
}

#[actix_web::test]
async fn declared_binding_requires_a_session_and_a_curve_account() {
    let context = context::Context::mock_sqlite().await;
    let app = test::init_service(server::app(context.clone())).await;

    let req = test::TestRequest::post()
        .uri("/api/auth/wrapping-key-binding")
        .set_json(serde_json::json!({
            "issued_at": 1_i64,
            "wrap_alg": "x25519",
            "signature": "aaaa",
        }))
        .to_request();
    let resp = test::call_service(&app, req).await;
    assert_eq!(resp.status(), StatusCode::UNAUTHORIZED);

    let alice = register_curve(&app, "alice@example.com").await;
    entity::users::Entity::update(entity::users::ActiveModel {
        id: entity::ActiveValue::Set(alice.user_id),
        key_type: entity::ActiveValue::Set("rsa".to_string()),
        ..Default::default()
    })
    .exec(&context.db)
    .await
    .unwrap();

    let req = test::TestRequest::post()
        .uri("/api/auth/wrapping-key-binding")
        .cookie(alice.jwt.clone())
        .set_json(serde_json::json!({
            "issued_at": 1_i64,
            "wrap_alg": "x25519",
            "signature": "aaaa",
        }))
        .to_request();
    let resp = test::call_service(&app, req).await;
    assert_eq!(resp.status(), StatusCode::UNPROCESSABLE_ENTITY);
}
