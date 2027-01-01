//! Storage quota accounting for staged content replacements and restores.
//!
//! A staged replacement keeps the active `size` until it finalizes, so the
//! quota checks also count the growth each staged replacement reserved.

#[path = "./helpers.rs"]
mod helpers;

use actix_web::{cookie::Cookie, http::StatusCode, test};
use entity::{ActiveValue, EntityTrait};
use hoodik::server;
use storage::data::app_file::AppFile;

fn create_body(name_hash: &str, size: i64) -> serde_json::Value {
    serde_json::json!({
        "encrypted_key": "encrypted-key",
        "encrypted_name": "note.md",
        "name_hash": name_hash,
        "mime": "text/markdown",
        "size": size,
        "chunks": 1,
        "editable": true,
    })
}

async fn set_user_quota(context: &context::Context, user_id: entity::Uuid, quota_bytes: Option<i64>) {
    let active = entity::users::ActiveModel {
        id: ActiveValue::Unchanged(user_id),
        quota: ActiveValue::Set(quota_bytes),
        ..Default::default()
    };
    entity::users::Entity::update(active)
        .exec(&context.db)
        .await
        .unwrap();
}

async fn upload_chunk<S, B>(
    app: &S,
    jwt: &Cookie<'static>,
    id: entity::Uuid,
    data: Vec<u8>,
) -> (StatusCode, String)
where
    S: actix_web::dev::Service<
        actix_http::Request,
        Response = actix_web::dev::ServiceResponse<B>,
        Error = actix_web::Error,
    >,
    B: actix_web::body::MessageBody,
{
    let req = test::TestRequest::post()
        .uri(
            format!(
                "/api/storage/{}?chunk=0&checksum={}",
                id,
                cryptfns::sha256::digest(data.as_slice())
            )
            .as_str(),
        )
        .cookie(jwt.clone())
        .append_header(("Content-Type", "application/octet-stream"))
        .set_payload(data)
        .to_request();
    let resp = test::call_service(app, req).await;
    let status = resp.status();
    let body = test::read_body(resp).await;
    (status, String::from_utf8_lossy(&body).to_string())
}

async fn create_and_fill<S, B>(app: &S, jwt: &Cookie<'static>, hash: &str, bytes: usize) -> AppFile
where
    S: actix_web::dev::Service<
        actix_http::Request,
        Response = actix_web::dev::ServiceResponse<B>,
        Error = actix_web::Error,
    >,
    B: actix_web::body::MessageBody,
{
    let req = test::TestRequest::post()
        .uri("/api/storage")
        .cookie(jwt.clone())
        .set_json(create_body(hash, bytes as i64))
        .to_request();
    let resp = test::call_service(app, req).await;
    assert_eq!(resp.status(), StatusCode::OK);
    let file: AppFile = test::read_body_json(resp).await;
    let (status, body) = upload_chunk(app, jwt, file.id, vec![b'a'; bytes]).await;
    assert_eq!(status, StatusCode::OK, "{}", body);
    serde_json::from_str(&body).unwrap()
}

async fn replace<S, B>(
    app: &S,
    jwt: &Cookie<'static>,
    id: entity::Uuid,
    size: i64,
    force: bool,
) -> (StatusCode, String)
where
    S: actix_web::dev::Service<
        actix_http::Request,
        Response = actix_web::dev::ServiceResponse<B>,
        Error = actix_web::Error,
    >,
    B: actix_web::body::MessageBody,
{
    let req = test::TestRequest::put()
        .uri(format!("/api/storage/{}/content", id).as_str())
        .cookie(jwt.clone())
        .set_json(serde_json::json!({ "size": size, "chunks": 1, "force": force }))
        .to_request();
    let resp = test::call_service(app, req).await;
    let status = resp.status();
    let body = test::read_body(resp).await;
    (status, String::from_utf8_lossy(&body).to_string())
}

async fn finalize<S, B>(app: &S, jwt: &Cookie<'static>, id: entity::Uuid) -> (StatusCode, String)
where
    S: actix_web::dev::Service<
        actix_http::Request,
        Response = actix_web::dev::ServiceResponse<B>,
        Error = actix_web::Error,
    >,
    B: actix_web::body::MessageBody,
{
    let req = test::TestRequest::post()
        .uri(format!("/api/storage/{}/finalize", id).as_str())
        .cookie(jwt.clone())
        .to_request();
    let resp = test::call_service(app, req).await;
    let status = resp.status();
    let body = test::read_body(resp).await;
    (status, String::from_utf8_lossy(&body).to_string())
}

async fn restore_v1<S, B>(app: &S, jwt: &Cookie<'static>, id: entity::Uuid) -> (StatusCode, String)
where
    S: actix_web::dev::Service<
        actix_http::Request,
        Response = actix_web::dev::ServiceResponse<B>,
        Error = actix_web::Error,
    >,
    B: actix_web::body::MessageBody,
{
    let req = test::TestRequest::post()
        .uri(format!("/api/storage/{}/versions/1/restore", id).as_str())
        .cookie(jwt.clone())
        .to_request();
    let resp = test::call_service(app, req).await;
    let status = resp.status();
    let body = test::read_body(resp).await;
    (status, String::from_utf8_lossy(&body).to_string())
}

/// Put the pending version's single chunk straight into the local store, the
/// way a direct-to-bucket write lands without passing through the relay.
fn store_pending_chunk(data_dir: &str, file: &AppFile, bytes: usize) {
    let pending = file.pending_version.expect("staged replacement");
    let dir = format!("{}/{}/v{}", data_dir, file.id, pending);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(format!("{}/000000.chunk", dir), vec![b'b'; bytes]).unwrap();
}

async fn file_row(context: &context::Context, id: entity::Uuid) -> entity::files::Model {
    entity::files::Entity::find_by_id(id)
        .one(&context.db)
        .await
        .unwrap()
        .unwrap()
}

async fn owned_total(context: &context::Context, user_id: entity::Uuid) -> i64 {
    use entity::{ColumnTrait, QueryFilter};
    let rows = entity::user_files::Entity::find()
        .filter(entity::user_files::Column::UserId.eq(user_id))
        .filter(entity::user_files::Column::IsOwner.eq(true))
        .all(&context.db)
        .await
        .unwrap();
    let mut total = 0;
    for r in rows {
        total += file_row(context, r.file_id).await.size.unwrap_or(0);
    }
    total
}

async fn stage_four<S, B>(app: &S, jwt: &Cookie<'static>, prefix: &str) -> Vec<entity::Uuid>
where
    S: actix_web::dev::Service<
        actix_http::Request,
        Response = actix_web::dev::ServiceResponse<B>,
        Error = actix_web::Error,
    >,
    B: actix_web::body::MessageBody,
{
    let mut ids = Vec::new();
    for i in 0..4 {
        ids.push(
            create_and_fill(app, jwt, &format!("{}{}", prefix, i), 1)
                .await
                .id,
        );
    }
    ids
}

#[actix_web::test]
async fn staged_replacements_count_toward_the_user_quota() {
    let context =
        context::Context::mock_with_data_dir(Some("../data/test-pending-user".to_string())).await;
    let app = test::init_service(server::app(context.clone())).await;
    let reg = helpers::register_curve25519(&app, "pending-user@test.com").await;
    set_user_quota(&context, reg.user_id, Some(1500)).await;

    let ids = stage_four(&app, &reg.jwt, "u").await;

    let (status, _) = replace(&app, &reg.jwt, ids[0], 1000, false).await;
    assert_eq!(status, StatusCode::OK);

    for id in &ids[1..] {
        let (status, body) = replace(&app, &reg.jwt, *id, 1000, false).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{}", body);
        assert!(body.contains("quota_exceeded"), "{}", body);
    }

    // Re-staging the same file replaces its own reservation instead of
    // adding to it.
    let (status, body) = replace(&app, &reg.jwt, ids[0], 1200, true).await;
    assert_eq!(status, StatusCode::OK, "{}", body);

    // Finishing the staged replacement commits it within the quota.
    let (status, body) = upload_chunk(&app, &reg.jwt, ids[0], vec![b'b'; 1200]).await;
    assert_eq!(status, StatusCode::OK, "{}", body);
    assert_eq!(owned_total(&context, reg.user_id).await, 1203);

    context.config.app.cleanup();
}

#[actix_web::test]
async fn staged_replacements_count_toward_the_instance_quota() {
    let mut context =
        context::Context::mock_with_data_dir(Some("../data/test-pending-instance".to_string()))
            .await;
    context.config.app.storage_instance_quota_bytes = Some(1500);
    let app = test::init_service(server::app(context.clone())).await;
    let reg = helpers::register_curve25519(&app, "pending-instance@test.com").await;

    let ids = stage_four(&app, &reg.jwt, "i").await;

    let (status, _) = replace(&app, &reg.jwt, ids[0], 1000, false).await;
    assert_eq!(status, StatusCode::OK);

    for id in &ids[1..] {
        let (status, body) = replace(&app, &reg.jwt, *id, 1000, false).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{}", body);
        assert!(body.contains("quota_exceeded"), "{}", body);
    }

    let (status, body) = upload_chunk(&app, &reg.jwt, ids[0], vec![b'b'; 1000]).await;
    assert_eq!(status, StatusCode::OK, "{}", body);
    assert_eq!(owned_total(&context, reg.user_id).await, 1003);

    context.config.app.cleanup();
}

/// Stage replacements while there is no quota, then set one, which leaves
/// staged replacements whose growth was never reserved. Finishing them one
/// after another must stop once the quota is reached.
#[actix_web::test]
async fn sequential_relayed_finishes_stop_at_the_quota() {
    let context =
        context::Context::mock_with_data_dir(Some("../data/test-pending-relay".to_string())).await;
    let app = test::init_service(server::app(context.clone())).await;
    let reg = helpers::register_curve25519(&app, "pending-relay@test.com").await;

    let ids = stage_four(&app, &reg.jwt, "r").await;
    for id in &ids {
        let (status, body) = replace(&app, &reg.jwt, *id, 1000, false).await;
        assert_eq!(status, StatusCode::OK, "{}", body);
    }
    set_user_quota(&context, reg.user_id, Some(1500)).await;

    let (status, body) = upload_chunk(&app, &reg.jwt, ids[0], vec![b'b'; 1000]).await;
    assert_eq!(status, StatusCode::OK, "{}", body);

    for id in &ids[1..] {
        let (status, body) = upload_chunk(&app, &reg.jwt, *id, vec![b'b'; 1000]).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{}", body);
        assert!(body.contains("quota_exceeded"), "{}", body);
        let row = file_row(&context, *id).await;
        assert_eq!(row.size, Some(1), "refused replacement keeps the active size");
        assert!(row.pending_version.is_some());
    }
    assert_eq!(owned_total(&context, reg.user_id).await, 1003);

    // Once space is freed the refused replacement can be retried.
    let req = test::TestRequest::delete()
        .uri(format!("/api/storage/{}", ids[0]).as_str())
        .cookie(reg.jwt.clone())
        .to_request();
    let resp = test::call_service(&app, req).await;
    assert_eq!(resp.status(), StatusCode::NO_CONTENT);
    let (status, body) = upload_chunk(&app, &reg.jwt, ids[1], vec![b'b'; 1000]).await;
    assert_eq!(status, StatusCode::OK, "{}", body);

    context.config.app.cleanup();
}

#[actix_web::test]
async fn sequential_direct_finalizes_stop_at_the_quota() {
    let data_dir = "../data/test-pending-direct";
    let context = context::Context::mock_with_data_dir(Some(data_dir.to_string())).await;
    let app = test::init_service(server::app(context.clone())).await;
    let reg = helpers::register_curve25519(&app, "pending-direct@test.com").await;

    let ids = stage_four(&app, &reg.jwt, "d").await;
    let mut staged = Vec::new();
    for id in &ids {
        let (status, body) = replace(&app, &reg.jwt, *id, 1000, false).await;
        assert_eq!(status, StatusCode::OK, "{}", body);
        let file: AppFile = serde_json::from_str(&body).unwrap();
        store_pending_chunk(data_dir, &file, 1000);
        staged.push(file);
    }
    set_user_quota(&context, reg.user_id, Some(1500)).await;

    let (status, body) = finalize(&app, &reg.jwt, staged[0].id).await;
    assert_eq!(status, StatusCode::OK, "{}", body);

    for file in &staged[1..] {
        let (status, body) = finalize(&app, &reg.jwt, file.id).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{}", body);
        assert!(body.contains("quota_exceeded"), "{}", body);
        let row = file_row(&context, file.id).await;
        assert_eq!(row.size, Some(1));
        assert!(row.pending_version.is_some());
    }
    assert_eq!(owned_total(&context, reg.user_id).await, 1003);

    context.config.app.cleanup();
}

#[actix_web::test]
async fn restoring_a_larger_version_is_held_to_the_quota() {
    let context =
        context::Context::mock_with_data_dir(Some("../data/test-pending-restore".to_string()))
            .await;
    let app = test::init_service(server::app(context.clone())).await;
    let reg = helpers::register_curve25519(&app, "pending-restore@test.com").await;

    // v1 is 1,000 bytes, v2 shrinks it to 1 byte.
    let file = create_and_fill(&app, &reg.jwt, "restore", 1000).await;
    let (status, body) = replace(&app, &reg.jwt, file.id, 1, false).await;
    assert_eq!(status, StatusCode::OK, "{}", body);
    let (status, body) = upload_chunk(&app, &reg.jwt, file.id, vec![b'b'; 1]).await;
    assert_eq!(status, StatusCode::OK, "{}", body);

    // Another file takes most of the quota.
    create_and_fill(&app, &reg.jwt, "restore-filler", 1000).await;
    set_user_quota(&context, reg.user_id, Some(1500)).await;

    let (status, body) = restore_v1(&app, &reg.jwt, file.id).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{}", body);
    assert!(body.contains("quota_exceeded"), "{}", body);
    assert_eq!(file_row(&context, file.id).await.size, Some(1));

    // With room again, the same restore goes through.
    set_user_quota(&context, reg.user_id, Some(5000)).await;
    let (status, body) = restore_v1(&app, &reg.jwt, file.id).await;
    assert_eq!(status, StatusCode::OK, "{}", body);
    assert_eq!(file_row(&context, file.id).await.size, Some(1000));

    context.config.app.cleanup();
}
