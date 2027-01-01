//! Public link metadata after the link expires.

#[path = "./helpers.rs"]
#[allow(dead_code)]
mod helpers;

use actix_web::test;
use hoodik::server;
use serde_json::{json, Value};

#[actix_web::test]
async fn metadata_refuses_expired_links_except_for_the_owner() {
    let context = context::Context::mock_sqlite().await;
    let app = test::init_service(server::app(context.clone())).await;

    let owner = helpers::seed_legacy_user(&context.db, "expiry-owner@example.com").await;
    helpers::seed_legacy_user(&context.db, "expiry-other@example.com").await;
    let file_id = helpers::seed_owned_files(&context.db, owner.user_id, 1).await[0];

    let login = |email: &str| {
        test::TestRequest::post()
            .uri("/api/auth/login")
            .set_json(json!({ "email": email, "password": helpers::LEGACY_PASSWORD }))
            .to_request()
    };
    let resp = test::call_service(&app, login("expiry-owner@example.com")).await;
    let owner_jwt = helpers::extract_cookies(resp.headers()).0.unwrap();
    let resp = test::call_service(&app, login("expiry-other@example.com")).await;
    let other_jwt = helpers::extract_cookies(resp.headers()).0.unwrap();

    let now = chrono::Utc::now().timestamp();
    let create = |expires_at: Option<i64>| {
        test::TestRequest::post()
            .uri("/api/links")
            .cookie(owner_jwt.clone())
            .set_json(json!({
                "file_id": file_id.to_string(),
                "signature": cryptfns::rsa::private::sign(&file_id.to_string(), &owner.rsa_private).unwrap(),
                "encrypted_name": "00",
                "encrypted_link_key": "00",
                "encrypted_file_key": "00",
                "encrypted_thumbnail": "01",
                "expires_at": expires_at
            }))
            .to_request()
    };

    let mut ids = Vec::new();
    for expires_at in [None, Some(now + 3600), Some(now - 3600)] {
        let resp = test::call_service(&app, create(expires_at)).await;
        assert_eq!(resp.status(), 201);
        let body: Value = test::read_body_json(resp).await;
        ids.push(body["id"].as_str().unwrap().to_string());
    }

    for id in &ids[..2] {
        let req = test::TestRequest::get()
            .uri(&format!("/api/links/{id}/metadata"))
            .to_request();
        let resp = test::call_service(&app, req).await;
        assert_eq!(resp.status(), 200);
        let body: Value = test::read_body_json(resp).await;
        assert_eq!(body["file_id"], json!(file_id.to_string()));
    }

    let expired = &ids[2];
    let uri = format!("/api/links/{expired}/metadata");

    for cookie in [None, Some(other_jwt.clone())] {
        let mut req = test::TestRequest::get().uri(&uri);
        if let Some(cookie) = cookie {
            req = req.cookie(cookie);
        }
        let resp = test::call_service(&app, req.to_request()).await;
        assert_eq!(resp.status(), 401);
        let body: Value = test::read_body_json(resp).await;
        assert_eq!(body["message"], json!("link_expired"));
        assert!(body.get("signature").is_none());
        assert!(body.get("file_id").is_none());
    }

    let req = test::TestRequest::default().method(actix_web::http::Method::HEAD)
        .uri(&format!("/api/links/{expired}"))
        .to_request();
    assert_eq!(test::call_service(&app, req).await.status(), 401);

    let req = test::TestRequest::get()
        .uri(&uri)
        .cookie(owner_jwt.clone())
        .to_request();
    let resp = test::call_service(&app, req).await;
    assert_eq!(resp.status(), 200);
    let body: Value = test::read_body_json(resp).await;
    assert_eq!(body["encrypted_thumbnail"], json!("01"));

    // The owner can still list, extend and delete expired links.
    let req = test::TestRequest::get()
        .uri("/api/links?with_expired=true")
        .cookie(owner_jwt.clone())
        .to_request();
    let listing: Value = test::call_and_read_body_json(&app, req).await;
    assert!(listing
        .as_array()
        .unwrap()
        .iter()
        .any(|link| link["id"] == json!(expired)));

    let req = test::TestRequest::put()
        .uri(&format!("/api/links/{expired}"))
        .cookie(owner_jwt.clone())
        .set_json(json!({ "expires_at": now + 3600 }))
        .to_request();
    assert_eq!(test::call_service(&app, req).await.status(), 200);

    let req = test::TestRequest::get().uri(&uri).to_request();
    assert_eq!(test::call_service(&app, req).await.status(), 200);

    let req = test::TestRequest::delete()
        .uri(&format!("/api/links/{expired}"))
        .cookie(owner_jwt)
        .to_request();
    assert!(test::call_service(&app, req).await.status().is_success());

    let req = test::TestRequest::get().uri(&uri).to_request();
    assert_eq!(test::call_service(&app, req).await.status(), 404);

    context.config.app.cleanup();
}
