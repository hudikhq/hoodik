//! Usage summaries report totals only.
//!
//! Shipped clients sum `stats[]` to get a user's size and file count, so the
//! array stays: at most one row, labelled "all", plus `total_size` and
//! `total_files`. Zero files stay an empty array.

#[path = "./helpers.rs"]
mod helpers;

use actix_web::{cookie::Cookie, http::StatusCode, test};
use entity::{files, ActiveValue, EntityTrait};
use hoodik::server;
use serde_json::{json, Value};
use storage::data::app_file::AppFile;
use storage::data::create_file::CreateFile;

fn owned_file(name_hash: &str, mime: &str, size: Option<i64>) -> CreateFile {
    let is_dir = mime == "dir";
    CreateFile {
        encrypted_key: Some("encrypted-key".to_string()),
        encrypted_name: Some("encrypted-name".to_string()),
        encrypted_thumbnail: None,
        search_tokens_root: None,
        search_tokens_file: None,
        content_tokens_root: None,
        content_tokens_file: None,
        name_hash: Some(name_hash.to_string()),
        mime: Some(mime.to_string()),
        size,
        chunks: if is_dir { None } else { Some(1) },
        file_id: None,
        file_modified_at: None,
        md5: None,
        sha1: None,
        sha256: None,
        blake2b: None,
        digest_tokens_root: None,
        digest_tokens_file: None,
        cipher: None,
        editable: None,
    }
}

fn assert_aggregate(body: &Value, total_size: i64, total_files: i64) {
    assert_eq!(body["total_size"].as_i64().unwrap(), total_size);
    assert_eq!(body["total_files"].as_i64().unwrap(), total_files);

    let stats = body["stats"].as_array().expect("stats array");
    assert!(stats.len() <= 1, "at most one stats row: {stats:?}");

    let summed_size: i64 = stats.iter().map(|row| row["size"].as_i64().unwrap()).sum();
    let summed_files: i64 = stats.iter().map(|row| row["count"].as_i64().unwrap()).sum();
    assert_eq!(summed_size, total_size);
    assert_eq!(summed_files, total_files);

    if total_files == 0 {
        assert!(stats.is_empty());
        return;
    }

    assert_eq!(stats.len(), 1);
    let mime = stats[0]["mime"].as_str().unwrap();
    assert_eq!(mime, "all");
    assert!(!mime.contains('/'));
    assert_ne!(mime, "dir");
}

async fn ok_json(app: &impl helpers::TestApp, req: actix_http::Request) -> Value {
    let resp = test::call_service(app, req).await;
    let status = resp.status();
    let bytes = test::read_body(resp).await;
    assert_eq!(
        status,
        StatusCode::OK,
        "{}",
        String::from_utf8_lossy(&bytes)
    );
    serde_json::from_slice(&bytes).unwrap()
}

async fn user_stats(app: &impl helpers::TestApp, jwt: &Cookie<'static>) -> Value {
    let req = test::TestRequest::post()
        .uri("/api/storage/stats")
        .cookie(jwt.clone())
        .to_request();
    ok_json(app, req).await
}

async fn admin_files(app: &impl helpers::TestApp, jwt: &Cookie<'static>) -> Value {
    let req = test::TestRequest::get()
        .uri("/api/admin/files")
        .cookie(jwt.clone())
        .to_request();
    ok_json(app, req).await
}

async fn admin_user(app: &impl helpers::TestApp, jwt: &Cookie<'static>, id: entity::Uuid) -> Value {
    let req = test::TestRequest::get()
        .uri(&format!("/api/admin/users/{id}"))
        .cookie(jwt.clone())
        .to_request();
    ok_json(app, req).await
}

async fn admin_user_update(
    app: &impl helpers::TestApp,
    jwt: &Cookie<'static>,
    id: entity::Uuid,
    quota: i64,
) -> Value {
    let req = test::TestRequest::put()
        .uri(&format!("/api/admin/users/{id}"))
        .cookie(jwt.clone())
        .set_json(json!({ "quota": quota }))
        .to_request();
    ok_json(app, req).await
}

#[actix_web::test]
async fn stats_routes_are_empty_without_files() {
    let context = context::Context::mock_with_data_dir(Some(
        "../data/test-stats-totals-empty".to_string(),
    ))
    .await;
    let app = test::init_service(server::app(context.clone())).await;
    let admin = helpers::register_curve25519(&app, "admin@example.com").await;
    let bob = helpers::register_curve25519(&app, "bob@example.com").await;

    for jwt in [&admin.jwt, &bob.jwt] {
        let body = user_stats(&app, jwt).await;
        assert_aggregate(&body, 0, 0);
        assert_eq!(body["used_space"].as_i64().unwrap(), 0);
        assert!(body.get("quota").is_some());
    }

    let files = admin_files(&app, &admin.jwt).await;
    assert_aggregate(&files, 0, 0);
    assert!(files.get("available_space").is_some());

    for id in [admin.user_id, bob.user_id] {
        let got = admin_user(&app, &admin.jwt, id).await;
        assert_aggregate(&got, 0, 0);
        let updated = admin_user_update(&app, &admin.jwt, id, 8192).await;
        assert_aggregate(&updated, 0, 0);
        assert_eq!(updated["user"]["quota"].as_i64().unwrap(), 8192);
    }

    context.config.app.cleanup();
}

#[actix_web::test]
async fn stats_routes_collapse_mime_types_into_one_row() {
    let context = context::Context::mock_with_data_dir(Some(
        "../data/test-stats-totals-mime".to_string(),
    ))
    .await;
    let app = test::init_service(server::app(context.clone())).await;
    let admin = helpers::register_curve25519(&app, "admin@example.com").await;
    let bob = helpers::register_curve25519(&app, "bob@example.com").await;

    for (name, mime, size) in [
        ("stats-totals-text", "text/plain", Some(2048)),
        ("stats-totals-image", "image/png", Some(4096)),
    ] {
        let req = test::TestRequest::post()
            .uri("/api/storage")
            .cookie(admin.jwt.clone())
            .set_json(owned_file(name, mime, size))
            .to_request();
        let resp = test::call_service(&app, req).await;
        assert_eq!(resp.status(), StatusCode::OK);
    }

    let req = test::TestRequest::post()
        .uri("/api/storage")
        .cookie(admin.jwt.clone())
        .set_json(owned_file("stats-totals-dir", "dir", None))
        .to_request();
    let resp = test::call_service(&app, req).await;
    assert_eq!(resp.status(), StatusCode::OK);
    let folder: AppFile = test::read_body_json(resp).await;

    // Directories cannot carry a size through the create route. A stored
    // size still counts toward used_space and stays out of the file totals.
    files::Entity::update(files::ActiveModel {
        id: ActiveValue::Unchanged(folder.id),
        size: ActiveValue::Set(Some(77)),
        ..Default::default()
    })
    .exec(&context.db)
    .await
    .unwrap();

    let body = user_stats(&app, &admin.jwt).await;
    assert_aggregate(&body, 6144, 2);
    assert_eq!(body["used_space"].as_i64().unwrap(), 6144 + 77);
    assert!(body.get("quota").is_some());
    assert!(!body.to_string().contains("image/png"));
    assert!(!body.to_string().contains("text/plain"));

    let bob_body = user_stats(&app, &bob.jwt).await;
    assert_aggregate(&bob_body, 0, 0);
    assert_eq!(bob_body["used_space"].as_i64().unwrap(), 0);

    let files_body = admin_files(&app, &admin.jwt).await;
    assert_aggregate(&files_body, 6144, 2);
    assert!(files_body.get("available_space").is_some());
    assert!(!files_body.to_string().contains("image/png"));

    let got = admin_user(&app, &admin.jwt, admin.user_id).await;
    assert_aggregate(&got, 6144, 2);

    let updated = admin_user_update(&app, &admin.jwt, admin.user_id, 9000).await;
    assert_aggregate(&updated, 6144, 2);
    assert_eq!(updated["user"]["quota"].as_i64().unwrap(), 9000);

    let bob_admin = admin_user(&app, &admin.jwt, bob.user_id).await;
    assert_aggregate(&bob_admin, 0, 0);

    context.config.app.cleanup();
}
