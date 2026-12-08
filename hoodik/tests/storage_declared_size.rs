//! What a file may store is bounded by the size it declared, which is what
//! the per-user and instance quotas are charged on: at most the declared size
//! plus the cipher's overhead per chunk, and at most one chunk per declared
//! byte. Honest uploads, real ciphertext of any supported cipher, still fit.

#[macro_use]
#[path = "./shares_common.rs"]
mod shares_common;

use actix_web::{http::StatusCode, test};
use cryptfns::asn1::{AuditEventActionEnum, ShareRoleEnum};
use cryptfns::cipher::Cipher;
use fs::tar::{tar_header, tar_padding_len, TAR_END_OF_ARCHIVE_LEN};
use hoodik::server;
use serde_json::{json, Value};
use storage::data::app_file::AppFile;

use crate::shares_common::*;

const MIB: i64 = 1024 * 1024;

fn create_body(name_hash: &str, size: i64, chunks: i64, cipher: &str) -> Value {
    json!({
        "encrypted_key": "encrypted-key",
        "encrypted_name": "encrypted-name",
        "name_hash": name_hash,
        "mime": "application/octet-stream",
        "size": size,
        "chunks": chunks,
        "cipher": cipher,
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

macro_rules! create {
    ($app:expr, $jwt:expr, $body:expr) => {{
        let (status, body) = call!(
            $app,
            test::TestRequest::post()
                .uri("/api/storage")
                .cookie($jwt.clone())
                .set_json($body)
        );
        assert_eq!(status, StatusCode::OK, "{}", String::from_utf8_lossy(&body));
        serde_json::from_slice::<AppFile>(&body).unwrap()
    }};
}

macro_rules! chunk {
    ($app:expr, $jwt:expr, $id:expr, $index:expr, $data:expr) => {{
        call!(
            $app,
            test::TestRequest::post()
                .uri(&format!("/api/storage/{}?chunk={}", $id, $index))
                .cookie($jwt.clone())
                .append_header(("Content-Type", "application/octet-stream"))
                .set_payload($data.clone())
        )
    }};
}

fn message(body: &[u8]) -> String {
    String::from_utf8_lossy(body).to_string()
}

fn stored_bytes(context: &context::Context) -> u64 {
    fn walk(dir: &std::path::Path) -> u64 {
        std::fs::read_dir(dir).map_or(0, |entries| {
            entries
                .map(|e| {
                    let e = e.unwrap();
                    let m = e.metadata().unwrap();
                    if m.is_dir() {
                        walk(&e.path())
                    } else {
                        m.len()
                    }
                })
                .sum()
        })
    }
    walk(std::path::Path::new(&context.config.app.data_dir))
}

fn overhead(cipher: Cipher) -> usize {
    cipher.overhead().unwrap()
}

/// A file cannot declare more chunks than bytes, on create and on a new
/// version: each chunk carries at least one byte of the declared size.
#[actix_web::test]
async fn chunk_count_is_bounded_by_the_declared_size() {
    let context =
        context::Context::mock_with_data_dir(Some("../data/test-declared-chunk-count".to_string()))
            .await;
    let app = test::init_service(server::app(context.clone())).await;
    register_curve25519_user!(app, user, "count@test.com");
    let jwt = user.jwt.clone();

    for (size, chunks) in [(1, 2), (1, 100_000_000), (10, 11)] {
        let (status, body) = call!(
            app,
            test::TestRequest::post()
                .uri("/api/storage")
                .cookie(jwt.clone())
                .set_json(create_body(
                    &format!("h-{chunks}"),
                    size,
                    chunks,
                    "aegis128l"
                ))
        );
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{size}/{chunks}");
        assert!(
            message(&body).contains("max_chunks_for_size"),
            "{}",
            message(&body)
        );
    }

    let mut body = create_body("note", 3, 1, "aegis128l");
    body["editable"] = json!(true);
    let file = create!(app, jwt, &body);
    let (status, body) = call!(
        app,
        test::TestRequest::put()
            .uri(&format!("/api/storage/{}/content", file.id))
            .cookie(jwt.clone())
            .set_json(json!({ "size": 2, "chunks": 3 }))
    );
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(message(&body).contains("max_chunks_for_size"));

    context.config.app.cleanup();
}

/// Real chunks of every cipher fit; one byte more than the declared size,
/// or a version over its total, is refused and not kept.
#[actix_web::test]
async fn chunks_are_held_to_the_declared_size() {
    let context =
        context::Context::mock_with_data_dir(Some("../data/test-declared-bytes".to_string())).await;
    let app = test::init_service(server::app(context.clone())).await;
    register_curve25519_user!(app, user, "bytes@test.com");
    let jwt = user.jwt.clone();

    // Honest uploads of real ciphertext, for every cipher.
    for cipher in [
        Cipher::Ascon128a,
        Cipher::ChaCha20Poly1305,
        Cipher::Aegis128L,
        Cipher::Aegis256,
    ] {
        let key = cipher.generate_key().unwrap();
        let file = create!(
            app,
            jwt,
            create_body(
                &format!("honest-{}", cipher.as_str()),
                1000,
                1,
                cipher.as_str()
            )
        );
        let ct = cipher.encrypt_chunk(&key, 0, 1, vec![1; 1000]).unwrap();
        let (status, body) = chunk!(app, jwt, file.id, 0, ct);
        assert_eq!(
            status,
            StatusCode::OK,
            "{}: {}",
            cipher.as_str(),
            message(&body)
        );
    }
    let before = stored_bytes(&context);

    // One byte past what 100 declared bytes allow.
    let file = create!(app, jwt, create_body("one-over", 100, 1, "aegis128l"));
    let (status, body) = chunk!(
        app,
        jwt,
        file.id,
        0,
        vec![0_u8; 100 + overhead(Cipher::Aegis128L) + 1]
    );
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(message(&body).contains("chunk_exceeds_declared_size"));

    // One byte declared, a full chunk sent.
    let file = create!(app, jwt, create_body("liar", 1, 1, "aegis128l"));
    let (status, _) = chunk!(app, jwt, file.id, 0, vec![0_u8; (4 * MIB) as usize]);
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);

    // Two chunks that each fit, but not together: 5 MiB declared.
    let full = vec![0_u8; (4 * MIB) as usize + overhead(Cipher::Aegis128L)];
    let file = create!(app, jwt, create_body("two", 5 * MIB, 2, "aegis128l"));
    let (status, _) = chunk!(app, jwt, file.id, 0, full);
    assert_eq!(status, StatusCode::OK);
    let (status, body) = chunk!(app, jwt, file.id, 1, full);
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(message(&body).contains("stored_bytes_exceed_declared"));

    assert_eq!(
        stored_bytes(&context) - before,
        full.len() as u64,
        "nothing refused is kept"
    );
    context.config.app.cleanup();
}

/// Parallel requests each pass the check against what was stored before
/// them; whichever finds the version over its allowance once its chunk is in
/// takes it back out, so what stays stored is within the allowance.
#[actix_web::test]
async fn parallel_chunks_cannot_overrun_the_allowance() {
    let context =
        context::Context::mock_with_data_dir(Some("../data/test-declared-parallel".to_string()))
            .await;
    let app = test::init_service(server::app(context.clone())).await;
    register_curve25519_user!(app, user, "parallel@test.com");
    let jwt = user.jwt.clone();

    let before = stored_bytes(&context);
    let full = vec![0_u8; (4 * MIB) as usize + overhead(Cipher::Aegis128L)];
    let file = create!(app, jwt, create_body("race", 5 * MIB, 2, "aegis128l"));
    let req = |i: i64| {
        test::TestRequest::post()
            .uri(&format!("/api/storage/{}?chunk={i}", file.id))
            .cookie(jwt.clone())
            .append_header(("Content-Type", "application/octet-stream"))
            .set_payload(full.clone())
            .to_request()
    };
    let (a, b) = tokio::join!(
        test::call_service(&app, req(0)),
        test::call_service(&app, req(1)),
    );
    let ok = [a.status(), b.status()]
        .iter()
        .filter(|s| s.is_success())
        .count();
    assert!(ok <= 1, "both chunks cannot stay");
    let allowance = 5 * MIB as u64 + 2 * overhead(Cipher::Aegis128L) as u64;
    assert!(stored_bytes(&context) - before <= allowance);
    context.config.app.cleanup();
}

fn tar_of(entries: &[(i64, &[u8])]) -> Vec<u8> {
    let mut out = Vec::new();
    for (idx, data) in entries {
        out.extend_from_slice(&tar_header(&format!("{idx:06}.enc"), data.len() as u64));
        out.extend_from_slice(data);
        out.extend(std::iter::repeat_n(0u8, tar_padding_len(data.len() as u64)));
    }
    out.extend(std::iter::repeat_n(0u8, TAR_END_OF_ARCHIVE_LEN));
    out
}

/// The tar route applies the same bounds, and a retried tar that rewrites
/// stored chunks is not counted twice.
#[actix_web::test]
async fn tar_uploads_are_held_to_the_declared_size() {
    let context =
        context::Context::mock_with_data_dir(Some("../data/test-declared-tar".to_string())).await;
    let app = test::init_service(server::app(context.clone())).await;
    register_curve25519_user!(app, user, "tar@test.com");
    let jwt = user.jwt.clone();
    let o = overhead(Cipher::Aegis128L);

    let post_tar = |id: entity::Uuid, body: Vec<u8>| {
        test::TestRequest::post()
            .uri(&format!("/api/storage/{id}?format=tar"))
            .cookie(jwt.clone())
            .append_header(("Content-Type", "application/x-tar"))
            .set_payload(body)
    };

    // Honest: two chunks of 10 + 6 declared bytes, sent twice (a retry).
    let file = create!(app, jwt, create_body("tar-honest", 16, 2, "aegis128l"));
    let a = vec![1_u8; 10 + o];
    let b = vec![2_u8; 6 + o];
    let (status, body) = call!(app, post_tar(file.id, tar_of(&[(0, &a)])));
    assert_eq!(status, StatusCode::OK, "{}", message(&body));
    let (status, body) = call!(app, post_tar(file.id, tar_of(&[(0, &a), (1, &b)])));
    assert_eq!(status, StatusCode::OK, "{}", message(&body));
    let file: AppFile = serde_json::from_slice(&body).unwrap();
    assert!(file.finished_upload_at.is_some());

    // Over: 1 byte declared, a full chunk in the archive.
    let before = stored_bytes(&context);
    let liar = create!(app, jwt, create_body("tar-liar", 1, 1, "aegis128l"));
    let big = vec![0_u8; (4 * MIB) as usize];
    let (status, _) = call!(app, post_tar(liar.id, tar_of(&[(0, &big)])));
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(stored_bytes(&context), before, "nothing refused is kept");
    context.config.app.cleanup();
}

/// Shared-folder uploads: a negative size is refused, and the instance
/// ceiling applies there as on create.
#[actix_web::test]
async fn shared_folder_uploads_are_held_to_the_quotas() {
    let mut context = context::Context::mock_sqlite().await;
    context.config.app.storage_instance_quota_bytes = Some(MIB as u64);
    let app = test::init_service(server::app(context.clone())).await;
    register_user!(app, context, alice, "alice@example.com");
    register_user!(app, context, bob, "bob@example.com");

    let folder = create_folder!(app, alice, "shared");
    let members = vec![
        FolderListMemberSpec {
            user: &alice,
            share_role: ShareRoleEnum::CoOwner,
            is_owner: true,
            signed_by: &alice,
        },
        FolderListMemberSpec {
            user: &bob,
            share_role: ShareRoleEnum::Editor,
            is_owner: false,
            signed_by: &alice,
        },
    ];
    let envelope = build_folder_share_envelope(
        &alice,
        &bob,
        ShareRoleEnum::Editor,
        folder.id,
        alice.user_id,
        random_nonce(),
        now_secs(),
        &members,
        &alice,
    );
    assert_eq!(
        post_share!(app, alice, envelope).status(),
        StatusCode::CREATED
    );

    let upload = |size: i64, chunks: i64| {
        let new_file_id = entity::Uuid::new_v4();
        let timestamp = now_secs();
        let sig = sign_no_recipient_event(
            &bob,
            new_file_id,
            AuditEventActionEnum::SharedFolderUpload,
            timestamp,
        );
        let mut body = build_upload_multikey_body(
            new_file_id,
            folder.id,
            &format!("mk-{size}-{chunks}"),
            vec![
                (alice.user_id, "wrap-for-alice", false),
                (bob.user_id, "wrap-for-bob", true),
            ],
            timestamp,
            None,
            sig,
            timestamp,
        );
        body["size"] = json!(size);
        body["chunks"] = json!(chunks);
        test::TestRequest::post()
            .uri("/api/storage/upload-multikey")
            .cookie(bob.jwt.clone())
            .set_json(&body)
            .to_request()
    };

    let resp = test::call_service(&app, upload(-1_000_000_000_000, 1)).await;
    assert_eq!(resp.status(), StatusCode::UNPROCESSABLE_ENTITY);
    let resp = test::call_service(&app, upload(1, 8)).await;
    assert_eq!(resp.status(), StatusCode::UNPROCESSABLE_ENTITY);
    let resp = test::call_service(&app, upload(2 * MIB, 1)).await;
    assert_eq!(
        resp.status(),
        StatusCode::BAD_REQUEST,
        "over the instance ceiling"
    );
    let resp = test::call_service(&app, upload(1024, 1)).await;
    assert_eq!(
        resp.status(),
        StatusCode::CREATED,
        "an honest upload still fits"
    );
}
