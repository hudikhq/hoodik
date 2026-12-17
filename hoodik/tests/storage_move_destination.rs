//! Destination checks for `POST /api/storage/move-many` and version fork.
//!
//! A move-many destination has to be a directory the caller owns. Moving a
//! folder under its own descendant is rejected. Version fork keeps an owned
//! directory, falls back to the caller's root for a shared directory, and
//! refuses anything else. Root (`file_id` null) is unchanged.

#[macro_use]
#[path = "./shares_common.rs"]
mod shares_common;

use actix_web::{http::StatusCode, test};
use cryptfns::asn1::{AuditEventActionEnum, ShareRoleEnum};
use entity::{files, user_files, ColumnTrait, EntityTrait, PaginatorTrait, QueryFilter};
use fs::prelude::{Fs, FsProviderContract};
use hoodik::server;
use serde_json::Value;
use storage::data::app_file::AppFile;
use storage::data::response::Response as StorageResponse;

use crate::shares_common::*;

macro_rules! post_move {
    ($app:expr, $user:expr, $ids:expr, $file_id:expr) => {{
        let req = actix_web::test::TestRequest::post()
            .uri("/api/storage/move-many")
            .cookie($user.jwt.clone())
            .set_json(&serde_json::json!({
                "ids": $ids,
                "file_id": $file_id,
            }))
            .to_request();
        let resp = actix_web::test::call_service(&$app, req).await;
        let status = resp.status();
        let body = actix_web::test::read_body(resp).await;
        (status, body)
    }};
}

fn assert_message(
    status: StatusCode,
    body: &[u8],
    expected: StatusCode,
    message: &str,
    context: &str,
) {
    let parsed: Value = serde_json::from_slice(body).unwrap_or_else(|_| {
        panic!(
            "{context}: status {status}, body not json: {}",
            String::from_utf8_lossy(body)
        )
    });
    assert_eq!(status, expected, "{context}: {parsed}");
    assert_eq!(parsed["message"], message, "{context}");
}

macro_rules! child_ids {
    ($app:expr, $user:expr, $dir:expr) => {{
        let dir_id: Option<entity::Uuid> = $dir;
        let uri = match dir_id {
            Some(id) => format!("/api/storage?dir_id={id}"),
            None => "/api/storage".to_string(),
        };
        let req = actix_web::test::TestRequest::get()
            .uri(&uri)
            .cookie($user.jwt.clone())
            .to_request();
        let resp = actix_web::test::call_service(&$app, req).await;
        let status = resp.status();
        let body = actix_web::test::read_body(resp).await;
        assert_eq!(status, StatusCode::OK, "{}", String::from_utf8_lossy(&body));
        let listing: StorageResponse = serde_json::from_slice(&body).unwrap();
        listing
            .children
            .into_iter()
            .map(|file| file.id)
            .collect::<Vec<_>>()
    }};
}

async fn stored_parent(
    db: &impl entity::ConnectionTrait,
    id: entity::Uuid,
) -> Option<entity::Uuid> {
    files::Entity::find_by_id(id)
        .one(db)
        .await
        .unwrap()
        .unwrap()
        .file_id
}

fn owner_and_reader<'a>(
    owner: &'a TestUser,
    reader: &'a TestUser,
) -> Vec<FolderListMemberSpec<'a>> {
    vec![
        FolderListMemberSpec {
            user: owner,
            share_role: ShareRoleEnum::CoOwner,
            is_owner: true,
            signed_by: owner,
        },
        FolderListMemberSpec {
            user: reader,
            share_role: ShareRoleEnum::Reader,
            is_owner: false,
            signed_by: owner,
        },
    ]
}

#[actix_web::test]
async fn reader_move_into_shared_folder_is_rejected_and_owner_can_share_again() {
    let context = context::Context::mock_sqlite().await;
    let app = test::init_service(server::app(context.clone())).await;

    register_user!(app, context, alice, "alice@example.com");
    register_user!(app, context, bob, "bob@example.com");
    register_user!(app, context, carol, "carol@example.com");

    let folder = create_folder!(app, alice, "alice-shared-folder");
    let members = owner_and_reader(&alice, &bob);
    grant_folder!(
        app,
        alice,
        bob,
        ShareRoleEnum::Reader,
        folder.id,
        alice,
        &members,
        alice
    );

    let bob_file = create_file!(app, bob, "bob-own-file");
    let (status, body) = post_move!(app, bob, vec![bob_file.id], Some(folder.id));
    assert_message(
        status,
        &body,
        StatusCode::BAD_REQUEST,
        "parent_directory_not_found",
        "reader move into shared folder",
    );
    assert!(stored_parent(&context.db, bob_file.id).await.is_none());

    let members = vec![
        FolderListMemberSpec {
            user: &alice,
            share_role: ShareRoleEnum::CoOwner,
            is_owner: true,
            signed_by: &alice,
        },
        FolderListMemberSpec {
            user: &bob,
            share_role: ShareRoleEnum::Reader,
            is_owner: false,
            signed_by: &alice,
        },
        FolderListMemberSpec {
            user: &carol,
            share_role: ShareRoleEnum::Reader,
            is_owner: false,
            signed_by: &alice,
        },
    ];
    let envelope = build_folder_share_envelope(
        &alice,
        &carol,
        ShareRoleEnum::Reader,
        folder.id,
        alice.user_id,
        random_nonce(),
        now_secs(),
        &members,
        &alice,
    );
    let resp = post_share!(app, alice, envelope);
    let status = resp.status();
    let body: Value = test::read_body_json(resp).await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
}

#[actix_web::test]
async fn move_many_rejects_file_missing_id_and_another_users_folder() {
    let context = context::Context::mock_sqlite().await;
    let app = test::init_service(server::app(context.clone())).await;

    register_user!(app, context, alice, "alice@example.com");
    register_user!(app, context, bob, "bob@example.com");

    let file = create_file!(app, alice, "alice-file");
    let plain = create_file!(app, alice, "alice-plain");
    let bob_folder = create_folder!(app, bob, "bob-private-folder");

    for (dest, label) in [
        (plain.id, "non-directory"),
        (entity::Uuid::new_v4(), "missing id"),
        (bob_folder.id, "another user's folder"),
    ] {
        let (status, body) = post_move!(app, alice, vec![file.id], Some(dest));
        assert_message(
            status,
            &body,
            StatusCode::BAD_REQUEST,
            "parent_directory_not_found",
            label,
        );
        assert!(
            stored_parent(&context.db, file.id).await.is_none(),
            "{label}"
        );
    }
}

#[actix_web::test]
async fn move_many_rejects_descendant_and_self_move() {
    let context = context::Context::mock_sqlite().await;
    let app = test::init_service(server::app(context.clone())).await;

    register_user!(app, context, alice, "alice@example.com");
    let folder_a = create_folder!(app, alice, "cycle-a");
    let folder_b = create_folder!(app, alice, "cycle-b", folder_a.id);
    let folder_c = create_folder!(app, alice, "cycle-c", folder_b.id);

    let (status, body) = post_move!(app, alice, vec![folder_a.id], Some(folder_a.id));
    assert_message(
        status,
        &body,
        StatusCode::BAD_REQUEST,
        "cannot_move_to_itself",
        "self move",
    );

    let (status, body) = post_move!(app, alice, vec![folder_a.id], Some(folder_c.id));
    assert_message(
        status,
        &body,
        StatusCode::BAD_REQUEST,
        "cannot_move_into_own_subtree",
        "move into descendant",
    );
    assert!(stored_parent(&context.db, folder_a.id).await.is_none());
    assert_eq!(
        stored_parent(&context.db, folder_c.id).await,
        Some(folder_b.id)
    );
}

#[actix_web::test]
async fn move_many_into_own_folder_and_back_to_root() {
    let context = context::Context::mock_sqlite().await;
    let app = test::init_service(server::app(context.clone())).await;

    register_user!(app, context, alice, "alice@example.com");
    let folder = create_folder!(app, alice, "own-dest");
    let file = create_file!(app, alice, "movable-file");

    let (status, body) = post_move!(app, alice, vec![file.id], Some(folder.id));
    assert_eq!(
        status,
        StatusCode::NO_CONTENT,
        "{}",
        String::from_utf8_lossy(&body)
    );
    let in_folder = child_ids!(app, alice, Some(folder.id));
    let at_root = child_ids!(app, alice, None);
    assert!(in_folder.contains(&file.id));
    assert!(!at_root.contains(&file.id));

    let (status, body) = post_move!(app, alice, vec![file.id], None::<entity::Uuid>);
    assert_eq!(
        status,
        StatusCode::NO_CONTENT,
        "{}",
        String::from_utf8_lossy(&body)
    );
    let in_folder = child_ids!(app, alice, Some(folder.id));
    let at_root = child_ids!(app, alice, None);
    assert!(!in_folder.contains(&file.id));
    assert!(at_root.contains(&file.id));
}

fn fork_body(name_hash: &str, parent: Option<entity::Uuid>) -> Value {
    serde_json::json!({
        "encrypted_key": "fork-key",
        "encrypted_name": "fork.md",
        "name_hash": name_hash,
        "mime": "text/markdown",
        "size": 1,
        "chunks": 1,
        "editable": true,
        "file_id": parent,
    })
}

#[actix_web::test]
async fn version_fork_requires_owned_directory_parent() {
    let context = context::Context::mock_with_data_dir(Some(
        "../data/test-move-destination-fork".to_string(),
    ))
    .await;
    let app = test::init_service(server::app(context.clone())).await;

    register_user!(app, context, owner, "owner@example.com");
    register_user!(app, context, other, "other@example.com");
    let own_folder = create_folder!(app, owner, "fork-own-folder");
    let other_folder = create_folder!(app, other, "fork-other-folder");

    // Editable note with one historical version, same sequence as the
    // version tests: upload v1, replace, upload v2, fork v1.
    let v1 = b"original".to_vec();
    let v2 = b"revised!".to_vec();
    let mut create = make_create_file_for(&owner, "note-with-history");
    create.mime = Some("text/markdown".to_string());
    create.editable = Some(true);
    create.size = Some(v1.len() as i64);
    create.chunks = Some(1);

    let req = test::TestRequest::post()
        .uri("/api/storage")
        .cookie(owner.jwt.clone())
        .set_json(&create)
        .to_request();
    let resp = test::call_service(&app, req).await;
    let status = resp.status();
    let body = test::read_body(resp).await;
    assert_eq!(status, StatusCode::OK, "{}", String::from_utf8_lossy(&body));
    let source: AppFile = serde_json::from_slice(&body).unwrap();

    let checksum = cryptfns::sha256::digest(v1.as_slice());
    let req = test::TestRequest::post()
        .uri(&format!(
            "/api/storage/{}?chunk=0&checksum={checksum}",
            source.id
        ))
        .cookie(owner.jwt.clone())
        .append_header(("Content-Type", "application/octet-stream"))
        .set_payload(v1.clone())
        .to_request();
    let resp = test::call_service(&app, req).await;
    let status = resp.status();
    let body = test::read_body(resp).await;
    assert_eq!(status, StatusCode::OK, "{}", String::from_utf8_lossy(&body));

    let req = test::TestRequest::put()
        .uri(&format!("/api/storage/{}/content", source.id))
        .cookie(owner.jwt.clone())
        .set_json(serde_json::json!({ "size": v2.len(), "chunks": 1 }))
        .to_request();
    let resp = test::call_service(&app, req).await;
    let status = resp.status();
    let body = test::read_body(resp).await;
    assert_eq!(status, StatusCode::OK, "{}", String::from_utf8_lossy(&body));

    let checksum = cryptfns::sha256::digest(v2.as_slice());
    let req = test::TestRequest::post()
        .uri(&format!(
            "/api/storage/{}?chunk=0&checksum={checksum}",
            source.id
        ))
        .cookie(owner.jwt.clone())
        .append_header(("Content-Type", "application/octet-stream"))
        .set_payload(v2.clone())
        .to_request();
    let resp = test::call_service(&app, req).await;
    let status = resp.status();
    let body = test::read_body(resp).await;
    assert_eq!(status, StatusCode::OK, "{}", String::from_utf8_lossy(&body));

    let req = test::TestRequest::get()
        .uri(&format!("/api/storage/{}/versions", source.id))
        .cookie(owner.jwt.clone())
        .to_request();
    let resp = test::call_service(&app, req).await;
    let body = test::read_body(resp).await;
    let versions: Vec<entity::file_versions::Model> = serde_json::from_slice(&body).unwrap();
    assert!(
        versions.iter().any(|version| version.version == 1),
        "v1 must be in history before the fork, got {versions:?}"
    );

    let before = files::Entity::find().count(&context.db).await.unwrap();
    for (parent, name_hash, label) in [
        (
            Some(other_folder.id),
            "fork-other-folder",
            "another user's folder",
        ),
        (Some(entity::Uuid::new_v4()), "fork-missing", "missing id"),
    ] {
        let req = test::TestRequest::post()
            .uri(&format!("/api/storage/{}/versions/1/fork", source.id))
            .cookie(owner.jwt.clone())
            .set_json(fork_body(name_hash, parent))
            .to_request();
        let resp = test::call_service(&app, req).await;
        let status = resp.status();
        let body = test::read_body(resp).await;
        assert_message(
            status,
            &body,
            StatusCode::BAD_REQUEST,
            "parent_directory_not_found",
            label,
        );
    }
    let after = files::Entity::find().count(&context.db).await.unwrap();
    assert_eq!(before, after, "a refused fork inserts nothing");

    let mut forked_ids = Vec::new();
    for (parent, name_hash, expected_parent) in [
        (Some(own_folder.id), "fork-own-folder", Some(own_folder.id)),
        (None, "fork-root", None),
    ] {
        let req = test::TestRequest::post()
            .uri(&format!("/api/storage/{}/versions/1/fork", source.id))
            .cookie(owner.jwt.clone())
            .set_json(fork_body(name_hash, parent))
            .to_request();
        let resp = test::call_service(&app, req).await;
        let status = resp.status();
        let body = test::read_body(resp).await;
        assert_eq!(status, StatusCode::OK, "{}", String::from_utf8_lossy(&body));
        let forked: AppFile = serde_json::from_slice(&body).unwrap();
        assert_eq!(forked.file_id, expected_parent);
        forked_ids.push(forked);
    }

    let in_folder = child_ids!(app, owner, Some(own_folder.id));
    let at_root = child_ids!(app, owner, None);
    assert!(in_folder.contains(&forked_ids[0].id));
    assert!(at_root.contains(&forked_ids[1].id));
    assert!(!at_root.contains(&forked_ids[0].id));

    let fs = Fs::new(&context.config);
    fs.purge_all(&source).await.unwrap();
    for forked in &forked_ids {
        fs.purge_all(forked).await.unwrap();
    }
    context.config.app.cleanup();
}

#[actix_web::test]
async fn version_fork_of_note_in_shared_folder_lands_in_callers_root() {
    let context = context::Context::mock_with_data_dir(Some(
        "../data/test-move-destination-shared-fork".to_string(),
    ))
    .await;
    let app = test::init_service(server::app(context.clone())).await;

    register_user!(app, context, alice, "alice@example.com");
    register_user!(app, context, bob, "bob@example.com");
    register_user!(app, context, carol, "carol@example.com");

    let folder = create_folder!(app, alice, "alice-editable-folder");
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
    grant_folder!(
        app,
        alice,
        bob,
        ShareRoleEnum::Editor,
        folder.id,
        alice,
        &members,
        alice
    );

    // Bob creates a note of his own inside Alice's folder through the
    // shared-folder upload route.
    let note_id = entity::Uuid::new_v4();
    let timestamp = now_secs();
    let event_signature = sign_no_recipient_event(
        &bob,
        note_id,
        AuditEventActionEnum::SharedFolderUpload,
        timestamp,
    );
    let mut body = build_upload_multikey_body(
        note_id,
        folder.id,
        "bob-shared-note",
        vec![
            (alice.user_id, "wrap-for-alice", false),
            (bob.user_id, "wrap-for-bob", true),
        ],
        timestamp,
        None,
        event_signature,
        timestamp,
    );
    body["mime"] = serde_json::json!("text/markdown");
    body["editable"] = serde_json::json!(true);
    let req = test::TestRequest::post()
        .uri("/api/storage/upload-multikey")
        .cookie(bob.jwt.clone())
        .set_json(&body)
        .to_request();
    let resp = test::call_service(&app, req).await;
    let status = resp.status();
    assert_eq!(
        status,
        StatusCode::CREATED,
        "{}",
        String::from_utf8_lossy(&test::read_body(resp).await)
    );
    assert_eq!(stored_parent(&context.db, note_id).await, Some(folder.id));

    let note = files::Entity::find_by_id(note_id)
        .one(&context.db)
        .await
        .unwrap()
        .unwrap();

    // Bob forks the note, sending its folder as the parent, as the clients do.
    let req = test::TestRequest::post()
        .uri(&format!(
            "/api/storage/{}/versions/{}/fork",
            note_id, note.active_version
        ))
        .cookie(bob.jwt.clone())
        .set_json(fork_body("bob-fork-shared", Some(folder.id)))
        .to_request();
    let resp = test::call_service(&app, req).await;
    let status = resp.status();
    let bytes = test::read_body(resp).await;
    assert_eq!(
        status,
        StatusCode::OK,
        "{}",
        String::from_utf8_lossy(&bytes)
    );
    let forked: AppFile = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(forked.file_id, None);
    assert_eq!(stored_parent(&context.db, forked.id).await, None);
    assert!(child_ids!(app, bob, None).contains(&forked.id));
    assert!(!child_ids!(app, alice, Some(folder.id)).contains(&forked.id));
    let bob_owner = user_files::Entity::find()
        .filter(user_files::Column::FileId.eq(forked.id))
        .filter(user_files::Column::UserId.eq(bob.user_id))
        .one(&context.db)
        .await
        .unwrap()
        .unwrap();
    assert!(bob_owner.is_owner);

    // Alice can still add Carol to the folder.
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
        FolderListMemberSpec {
            user: &carol,
            share_role: ShareRoleEnum::Reader,
            is_owner: false,
            signed_by: &alice,
        },
    ];
    let envelope = build_folder_share_envelope_with_entries(
        &alice,
        &carol,
        ShareRoleEnum::Reader,
        folder.id,
        alice.user_id,
        vec![
            (folder.id, b"wrap-folder".to_vec()),
            (note_id, b"wrap-note".to_vec()),
        ],
        random_nonce(),
        now_secs(),
        &members,
        &alice,
    );
    let resp = post_share!(app, alice, envelope);
    let status = resp.status();
    let body: Value = test::read_body_json(resp).await;
    assert_eq!(status, StatusCode::CREATED, "{body}");

    let fs = Fs::new(&context.config);
    fs.purge_all(&forked).await.unwrap();
    context.config.app.cleanup();
}
