//! Legacy (RSA + bcrypt) password change: the signature proof is bound to the
//! password-change context, the current-password proof keeps working, and
//! OPAQUE accounts stay on the PAKE flow.

#[path = "./helpers.rs"]
#[allow(dead_code)]
mod helpers;

use actix_web::test;
use entity::{ColumnTrait, EntityTrait, QueryFilter};
use hoodik::server;
use serde_json::json;

const PREFIX: &str = "hoodik-change-password-v1:";
const NEW_PASSWORD: &str = "a-brand-new-legacy-passphrase-77";

async fn stored_private_key(db: &impl entity::ConnectionTrait, id: entity::Uuid) -> Option<String> {
    entity::users::Entity::find()
        .filter(entity::users::Column::Id.eq(id))
        .one(db)
        .await
        .unwrap()
        .unwrap()
        .encrypted_private_key
}

async fn login_status(app: &impl helpers::TestApp, email: &str, password: &str) -> u16 {
    let req = test::TestRequest::post()
        .uri("/api/auth/login")
        .set_json(json!({ "email": email, "password": password }))
        .to_request();
    test::call_service(app, req).await.status().as_u16()
}

#[actix_web::test]
async fn signature_over_bare_password_is_not_accepted() {
    let context = context::Context::mock_sqlite().await;
    let app = test::init_service(server::app(context.clone())).await;
    let email = "legacy-bare@example.com";
    let owner = helpers::seed_legacy_user(&context.db, email).await;

    // A signature by the account key over the bare new password, as produced
    // for other purposes that sign a bare identifier.
    let bare = cryptfns::rsa::private::sign(NEW_PASSWORD, &owner.rsa_private).unwrap();
    let req = test::TestRequest::post()
        .uri("/api/auth/account/change-password")
        .set_json(json!({
            "email": email,
            "password": NEW_PASSWORD,
            "encrypted_private_key": "unchanged",
            "signature": bare
        }))
        .to_request();
    let resp = test::call_service(&app, req).await;
    assert!(
        !resp.status().is_success(),
        "bare signature must be rejected"
    );

    assert_eq!(
        stored_private_key(&context.db, owner.user_id)
            .await
            .as_deref(),
        Some("legacy-encrypted-key")
    );
    assert_eq!(
        login_status(&app, email, helpers::LEGACY_PASSWORD).await,
        200
    );
    assert_eq!(login_status(&app, email, NEW_PASSWORD).await, 401);

    context.config.app.cleanup();
}

#[actix_web::test]
async fn link_signature_cannot_change_the_password() {
    let context = context::Context::mock_sqlite().await;
    let app = test::init_service(server::app(context.clone())).await;
    let email = "legacy-link@example.com";
    let owner = helpers::seed_legacy_user(&context.db, email).await;
    let file_id = helpers::seed_owned_files(&context.db, owner.user_id, 1).await[0];

    // Public link created through the API by the logged-in owner.
    let req = test::TestRequest::post()
        .uri("/api/auth/login")
        .set_json(json!({ "email": email, "password": helpers::LEGACY_PASSWORD }))
        .to_request();
    let resp = test::call_service(&app, req).await;
    let (jwt, _) = helpers::extract_cookies(resp.headers());
    let link_sig = cryptfns::rsa::private::sign(&file_id.to_string(), &owner.rsa_private).unwrap();
    let req = test::TestRequest::post()
        .uri("/api/links")
        .cookie(jwt.unwrap())
        .set_json(json!({
            "file_id": file_id.to_string(),
            "signature": link_sig,
            "encrypted_name": "00",
            "encrypted_link_key": "00",
            "encrypted_file_key": "00"
        }))
        .to_request();
    let resp = test::call_service(&app, req).await;
    assert_eq!(resp.status(), 201);
    let link: serde_json::Value = test::read_body_json(resp).await;

    // Anyone holding the link can read its metadata without a session.
    let req = test::TestRequest::get()
        .uri(&format!(
            "/api/links/{}/metadata",
            link["id"].as_str().unwrap()
        ))
        .to_request();
    let meta: serde_json::Value = test::read_body_json(test::call_service(&app, req).await).await;
    let fid = meta["file_id"].as_str().unwrap().to_string();

    let req = test::TestRequest::post()
        .uri("/api/auth/account/change-password")
        .set_json(json!({
            "email": meta["owner_email"],
            "password": fid,
            "encrypted_private_key": "x",
            "signature": meta["signature"]
        }))
        .to_request();
    let resp = test::call_service(&app, req).await;
    assert!(
        !resp.status().is_success(),
        "link signature must be rejected"
    );

    assert_eq!(
        stored_private_key(&context.db, owner.user_id)
            .await
            .as_deref(),
        Some("legacy-encrypted-key")
    );
    assert_eq!(
        login_status(&app, email, helpers::LEGACY_PASSWORD).await,
        200
    );
    assert_eq!(login_status(&app, email, &fid).await, 401);

    context.config.app.cleanup();
}

#[actix_web::test]
async fn signature_over_prefixed_password_changes_the_password() {
    let context = context::Context::mock_sqlite().await;
    let app = test::init_service(server::app(context.clone())).await;
    let email = "legacy-prefixed@example.com";
    let owner = helpers::seed_legacy_user(&context.db, email).await;

    let sig = cryptfns::rsa::private::sign(&format!("{PREFIX}{NEW_PASSWORD}"), &owner.rsa_private)
        .unwrap();
    let req = test::TestRequest::post()
        .uri("/api/auth/account/change-password")
        .set_json(json!({
            "email": email,
            "password": NEW_PASSWORD,
            "encrypted_private_key": "rewrapped",
            "signature": sig
        }))
        .to_request();
    let resp = test::call_service(&app, req).await;
    assert_eq!(resp.status(), 204);

    assert_eq!(
        stored_private_key(&context.db, owner.user_id)
            .await
            .as_deref(),
        Some("rewrapped")
    );
    assert_eq!(login_status(&app, email, NEW_PASSWORD).await, 200);
    assert_eq!(
        login_status(&app, email, helpers::LEGACY_PASSWORD).await,
        401
    );

    context.config.app.cleanup();
}

#[actix_web::test]
async fn current_password_proof_still_changes_the_password() {
    let context = context::Context::mock_sqlite().await;
    let app = test::init_service(server::app(context.clone())).await;
    let email = "legacy-current@example.com";
    helpers::seed_legacy_user(&context.db, email).await;

    let req = test::TestRequest::post()
        .uri("/api/auth/account/change-password")
        .set_json(json!({
            "email": email,
            "password": NEW_PASSWORD,
            "encrypted_private_key": "rewrapped",
            "current_password": helpers::LEGACY_PASSWORD
        }))
        .to_request();
    let resp = test::call_service(&app, req).await;
    assert_eq!(resp.status(), 204);
    assert_eq!(login_status(&app, email, NEW_PASSWORD).await, 200);

    context.config.app.cleanup();
}
