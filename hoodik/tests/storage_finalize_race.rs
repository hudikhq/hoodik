#[path = "./helpers.rs"]
mod helpers;

use actix_web::{cookie::Cookie, http::StatusCode, test};
use entity::{file_versions, files, ColumnTrait, EntityTrait, QueryFilter};
use hoodik::server;
use storage::data::{app_file::AppFile, create_file::CreateFile};

const EDITS: usize = 25;

fn editable_create(size: i64, chunks: i64) -> CreateFile {
    CreateFile {
        encrypted_key: Some("encrypted-key".to_string()),
        encrypted_name: Some("note.enc".to_string()),
        encrypted_thumbnail: None,
        search_tokens_root: None,
        search_tokens_file: None,
        content_tokens_root: None,
        content_tokens_file: None,
        name_hash: Some("0123456789abcdef0123456789abcdef".to_string()),
        mime: Some("text/markdown".to_string()),
        size: Some(size),
        chunks: Some(chunks),
        file_id: None,
        file_modified_at: None,
        md5: None,
        sha1: None,
        sha256: None,
        blake2b: None,
        digest_tokens_root: None,
        digest_tokens_file: None,
        cipher: None,
        editable: Some(true),
    }
}

fn chunk_request(
    file_id: &str,
    chunk: i64,
    data: &[u8],
    jwt: &Cookie<'static>,
) -> actix_http::Request {
    let checksum = cryptfns::crc::crc16_digest(data);
    test::TestRequest::post()
        .uri(&format!(
            "/api/storage/{file_id}?chunk={chunk}&checksum={checksum}&checksum_function=crc16"
        ))
        .cookie(jwt.clone())
        .set_payload(data.to_vec())
        .to_request()
}

/// The last chunks of an edit uploaded in parallel, as the transfer pipeline
/// does, all succeed, and every edit is committed exactly once.
///
/// Each request stores its chunk, lists the stored chunks and finalizes when
/// the list is complete. When both requests finish storing before either
/// lists, both see a complete version and both finalize. Finalizing must then
/// be idempotent: the request that loses the race answers like the winner
/// instead of failing, and no edit is committed twice.
#[actix_web::test]
async fn parallel_last_chunks_finalize_an_edit_exactly_once() {
    let context =
        context::Context::mock_with_data_dir(Some("../data/test-finalize-race".to_string())).await;
    let app = test::init_service(server::app(context.clone())).await;
    let jwt = helpers::register_curve25519(&app, "race@test.com")
        .await
        .jwt;

    let req = test::TestRequest::post()
        .uri("/api/storage")
        .cookie(jwt.clone())
        .set_json(editable_create(10, 1))
        .to_request();
    let file: AppFile = serde_json::from_slice(&test::call_and_read_body(&app, req).await).unwrap();
    let id = file.id.to_string();

    let resp = test::call_service(&app, chunk_request(&id, 0, &[1u8; 10], &jwt)).await;
    assert_eq!(resp.status(), StatusCode::OK, "initial upload");

    for edit in 0..EDITS {
        let req = test::TestRequest::put()
            .uri(&format!("/api/storage/{id}/content"))
            .cookie(jwt.clone())
            .set_json(serde_json::json!({ "size": 20, "chunks": 2 }))
            .to_request();
        let resp = test::call_service(&app, req).await;
        assert_eq!(
            resp.status(),
            StatusCode::OK,
            "edit {edit}: replace content"
        );

        let a = chunk_request(&id, 0, &[2u8; 10], &jwt);
        let b = chunk_request(&id, 1, &[3u8; 10], &jwt);
        let (ra, rb) = tokio::join!(test::call_service(&app, a), test::call_service(&app, b));
        let (sa, sb) = (ra.status(), rb.status());
        let body_a = test::read_body(ra).await;
        let body_b = test::read_body(rb).await;
        assert!(
            sa.is_success() && sb.is_success(),
            "edit {edit}: both chunk uploads must succeed, got {sa} {:?} and {sb} {:?}",
            String::from_utf8_lossy(&body_a),
            String::from_utf8_lossy(&body_b),
        );

        let row = files::Entity::find_by_id(file.id)
            .one(&context.db)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(
            row.active_version,
            edit as i32 + 2,
            "edit {edit}: committed once"
        );
        assert_eq!(
            row.pending_version, None,
            "edit {edit}: nothing left pending"
        );
        assert_eq!(row.size, Some(20));
        assert_eq!(row.chunks, Some(2));
        assert!(row.finished_upload_at.is_some());
    }

    let mut history: Vec<i32> = file_versions::Entity::find()
        .filter(file_versions::Column::FileId.eq(file.id))
        .all(&context.db)
        .await
        .unwrap()
        .into_iter()
        .map(|v| v.version)
        .collect();
    history.sort_unstable();
    let expected: Vec<i32> = (1..=EDITS as i32).collect();
    assert_eq!(history, expected, "one snapshot per edit, none twice");

    // The committed content is the last edit's.
    let req = test::TestRequest::get()
        .uri(&format!("/api/storage/{id}?chunk=1"))
        .cookie(jwt.clone())
        .to_request();
    let body = test::call_and_read_body(&app, req).await;
    assert_eq!(body.as_ref(), &[3u8; 10]);

    context.config.app.cleanup();
}
