//! Empty files.
//!
//! An empty file is stored like any other: `size = 0` and one chunk, the
//! encryption of no data (an authentication tag only). This is what the
//! `transfer` crate already computes for an empty input, so the upload,
//! finalize, download, version and fork paths stay the same.

#[path = "./helpers.rs"]
mod helpers;

use actix_web::{http::StatusCode, test};
use cryptfns::cipher::Cipher;
use fs::prelude::{Fs, FsProviderContract};
use hoodik::server;
use storage::data::app_file::AppFile;

/// The single chunk of an empty file, as a client produces it.
fn empty_chunk() -> Vec<u8> {
    let cipher = Cipher::Ascon128a;
    let key = cipher.generate_key().unwrap();
    let chunk = cipher.encrypt_chunk(&key, 0, 1, Vec::new()).unwrap();
    assert!(!chunk.is_empty(), "the encryption of no data is not empty");
    chunk
}

fn create_body(
    name: &str,
    size: Option<i64>,
    chunks: Option<i64>,
    mime: &str,
) -> serde_json::Value {
    serde_json::json!({
        "encrypted_key": "encrypted-key",
        "encrypted_name": format!("{name}.enc"),
        "name_hash": helpers::name_tag(name),
        "mime": mime,
        "size": size,
        "chunks": chunks,
        "editable": mime == "text/markdown",
    })
}

macro_rules! call {
    ($app:expr, $req:expr) => {{
        let resp = test::call_service(&$app, $req.to_request()).await;
        let status = resp.status();
        let body = test::read_body(resp).await.to_vec();
        (status, body)
    }};
}

macro_rules! upload {
    ($app:expr, $jwt:expr, $id:expr, $data:expr) => {{
        let (status, body) = call!(
            $app,
            test::TestRequest::post()
                .uri(&format!("/api/storage/{}?chunk=0", $id))
                .cookie($jwt.clone())
                .append_header(("Content-Type", "application/octet-stream"))
                .set_payload($data.clone())
        );
        assert_eq!(status, StatusCode::OK, "{}", String::from_utf8_lossy(&body));
        serde_json::from_slice::<AppFile>(&body).unwrap()
    }};
}

macro_rules! download {
    ($app:expr, $jwt:expr, $uri:expr) => {{
        let (status, body) = call!(
            $app,
            test::TestRequest::get().uri(&$uri).cookie($jwt.clone())
        );
        assert_eq!(status, StatusCode::OK, "{}", String::from_utf8_lossy(&body));
        body
    }};
}

macro_rules! replace {
    ($app:expr, $jwt:expr, $id:expr, $size:expr) => {{
        call!(
            $app,
            test::TestRequest::put()
                .uri(&format!("/api/storage/{}/content", $id))
                .cookie($jwt.clone())
                .set_json(serde_json::json!({ "size": $size, "chunks": 1 }))
        )
    }};
}

/// An empty file goes through the regular flow: created, its one chunk
/// uploaded, finalized, and served back as that chunk.
#[actix_web::test]
async fn test_empty_file_round_trip() {
    let context =
        context::Context::mock_with_data_dir(Some("../data/test-empty-round-trip".to_string()))
            .await;
    let app = test::init_service(server::app(context.clone())).await;
    let jwt = helpers::register_curve25519(&app, "empty@test.com")
        .await
        .jwt;

    let (status, body) = call!(
        app,
        test::TestRequest::post()
            .uri("/api/storage")
            .cookie(jwt.clone())
            .set_json(create_body("empty", Some(0), Some(1), "text/plain"))
    );
    assert_eq!(status, StatusCode::OK, "{}", String::from_utf8_lossy(&body));
    let file: AppFile = serde_json::from_slice(&body).unwrap();
    assert_eq!(file.size, Some(0));
    assert_eq!(file.chunks, Some(1));
    assert!(
        file.finished_upload_at.is_none(),
        "not finished before its chunk is uploaded"
    );

    let chunk = empty_chunk();
    let file = upload!(app, jwt, file.id, chunk);
    assert!(file.finished_upload_at.is_some());
    assert_eq!(file.chunks_stored, Some(1));
    assert_eq!(file.size, Some(0));

    // A second chunk is out of range, as for any one-chunk file.
    let (status, _) = call!(
        app,
        test::TestRequest::post()
            .uri(&format!("/api/storage/{}?chunk=1", file.id))
            .cookie(jwt.clone())
            .append_header(("Content-Type", "application/octet-stream"))
            .set_payload(chunk.clone())
    );
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);

    let full = download!(app, jwt, format!("/api/storage/{}", file.id));
    assert_eq!(full, chunk);
    let first = download!(app, jwt, format!("/api/storage/{}?chunk=0", file.id));
    assert_eq!(first, chunk);

    let tar = download!(app, jwt, format!("/api/storage/{}?format=tar", file.id));
    let entries = transfer::tar::extract_tar(&tar).unwrap();
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].name, "000000.enc");
    assert_eq!(entries[0].data, chunk);

    let listed = download!(app, jwt, format!("/api/storage/{}/metadata", file.id));
    let listed: AppFile = serde_json::from_slice(&listed).unwrap();
    assert_eq!(listed.size, Some(0));
    assert!(listed.finished_upload_at.is_some());

    Fs::new(&context.config).purge_all(&file).await.unwrap();
    context.config.app.cleanup();
}

/// Only the lower bound of `size` moved: a negative size, a file with no
/// chunk, and a directory with a size are still refused, and nothing is
/// created for them.
#[actix_web::test]
async fn test_sizes_that_stay_refused() {
    use entity::{EntityTrait, PaginatorTrait};

    let context =
        context::Context::mock_with_data_dir(Some("../data/test-empty-refused".to_string())).await;
    let app = test::init_service(server::app(context.clone())).await;
    let jwt = helpers::register_curve25519(&app, "refused@test.com")
        .await
        .jwt;

    for (name, size, chunks, mime) in [
        ("negative", Some(-1), Some(1), "text/plain"),
        ("no-chunk", Some(0), Some(0), "text/plain"),
        ("negative-chunks", Some(0), Some(-1), "text/plain"),
        ("no-size", None, Some(1), "text/plain"),
        ("dir-with-size", Some(0), None, "dir"),
    ] {
        let (status, body) = call!(
            app,
            test::TestRequest::post()
                .uri("/api/storage")
                .cookie(jwt.clone())
                .set_json(create_body(name, size, chunks, mime))
        );
        assert_eq!(
            status,
            StatusCode::UNPROCESSABLE_ENTITY,
            "{name}: {}",
            String::from_utf8_lossy(&body)
        );
    }
    assert_eq!(
        entity::files::Entity::find()
            .count(&context.db)
            .await
            .unwrap(),
        0
    );

    // Same bounds for a new version of an editable file.
    let (status, body) = call!(
        app,
        test::TestRequest::post()
            .uri("/api/storage")
            .cookie(jwt.clone())
            .set_json(create_body("note", Some(3), Some(1), "text/markdown"))
    );
    assert_eq!(status, StatusCode::OK);
    let file: AppFile = serde_json::from_slice(&body).unwrap();
    upload!(app, jwt, file.id, b"abc".to_vec());
    for payload in [
        serde_json::json!({ "size": -1, "chunks": 1 }),
        serde_json::json!({ "size": 0, "chunks": 0 }),
        serde_json::json!({ "size": 0 }),
    ] {
        let (status, _) = call!(
            app,
            test::TestRequest::put()
                .uri(&format!("/api/storage/{}/content", file.id))
                .cookie(jwt.clone())
                .set_json(&payload)
        );
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{payload}");
    }
    let file: AppFile = serde_json::from_slice(&download!(
        app,
        jwt,
        format!("/api/storage/{}/metadata", file.id)
    ))
    .unwrap();
    assert!(file.pending_version.is_none(), "no edit was started");
    assert_eq!(file.size, Some(3));

    Fs::new(&context.config).purge_all(&file).await.unwrap();
    context.config.app.cleanup();
}

/// An editable file can be emptied and filled again; the empty version is
/// kept in history, restored and forked like any other.
#[actix_web::test]
async fn test_editable_file_emptied_restored_and_forked() {
    let context =
        context::Context::mock_with_data_dir(Some("../data/test-empty-versions".to_string())).await;
    let app = test::init_service(server::app(context.clone())).await;
    let jwt = helpers::register_curve25519(&app, "versions@test.com")
        .await
        .jwt;

    let v1 = b"first content".to_vec();
    let (status, body) = call!(
        app,
        test::TestRequest::post()
            .uri("/api/storage")
            .cookie(jwt.clone())
            .set_json(create_body(
                "note",
                Some(v1.len() as i64),
                Some(1),
                "text/markdown"
            ))
    );
    assert_eq!(status, StatusCode::OK);
    let file: AppFile = serde_json::from_slice(&body).unwrap();
    upload!(app, jwt, file.id, v1);

    // v2: emptied. The previous content keeps being served until the
    // empty version's chunk lands.
    let (status, body) = replace!(app, jwt, file.id, 0);
    assert_eq!(status, StatusCode::OK, "{}", String::from_utf8_lossy(&body));
    let pending: AppFile = serde_json::from_slice(&body).unwrap();
    assert_eq!(pending.pending_version, Some(2));
    assert_eq!(pending.pending_size, Some(0));
    assert_eq!(download!(app, jwt, format!("/api/storage/{}", file.id)), v1);

    let empty = empty_chunk();
    let file = upload!(app, jwt, file.id, empty);
    assert_eq!(file.active_version, 2);
    assert_eq!(file.size, Some(0));
    assert!(file.pending_version.is_none());
    assert_eq!(
        download!(app, jwt, format!("/api/storage/{}", file.id)),
        empty
    );

    // v3: filled again.
    let v3 = b"third".to_vec();
    let (status, _) = replace!(app, jwt, file.id, v3.len());
    assert_eq!(status, StatusCode::OK);
    let file = upload!(app, jwt, file.id, v3);
    assert_eq!(file.active_version, 3);
    assert_eq!(file.size, Some(v3.len() as i64));

    // The empty version is in history with its size and chunk.
    let versions: Vec<entity::file_versions::Model> = serde_json::from_slice(&download!(
        app,
        jwt,
        format!("/api/storage/{}/versions", file.id)
    ))
    .unwrap();
    let v2 = versions
        .iter()
        .find(|v| v.version == 2)
        .expect("the empty version is kept");
    assert_eq!((v2.size, v2.chunks), (0, 1));
    assert_eq!(
        download!(
            app,
            jwt,
            format!("/api/storage/{}/versions/2?chunk=0", file.id)
        ),
        empty
    );

    // Fork of the empty version: a new, finished, empty file.
    let (status, body) = call!(
        app,
        test::TestRequest::post()
            .uri(&format!("/api/storage/{}/versions/2/fork", file.id))
            .cookie(jwt.clone())
            .set_json(create_body(
                "note copy",
                Some(999),
                Some(999),
                "text/markdown"
            ))
    );
    assert_eq!(status, StatusCode::OK, "{}", String::from_utf8_lossy(&body));
    let forked: AppFile = serde_json::from_slice(&body).unwrap();
    assert_eq!((forked.size, forked.chunks), (Some(0), Some(1)));
    assert!(forked.finished_upload_at.is_some());
    assert_eq!(
        download!(app, jwt, format!("/api/storage/{}", forked.id)),
        empty
    );

    // Restore of the empty version: the file is empty again.
    let (status, body) = call!(
        app,
        test::TestRequest::post()
            .uri(&format!("/api/storage/{}/versions/2/restore", file.id))
            .cookie(jwt.clone())
    );
    assert_eq!(status, StatusCode::OK, "{}", String::from_utf8_lossy(&body));
    let restored: AppFile = serde_json::from_slice(&body).unwrap();
    assert!(restored.active_version > 3);
    assert_eq!((restored.size, restored.chunks), (Some(0), Some(1)));
    assert_eq!(
        download!(app, jwt, format!("/api/storage/{}", file.id)),
        empty
    );

    let fs = Fs::new(&context.config);
    fs.purge_all(&restored).await.unwrap();
    fs.purge_all(&forked).await.unwrap();
    context.config.app.cleanup();
}
