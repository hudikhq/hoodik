use context::Context;
use entity::{
    files, user_files, ActiveModelTrait, ActiveValue, ColumnTrait, EntityTrait, PaginatorTrait,
    QueryFilter,
};

use crate::{data::create_file::CreateFile, mock::create_file, repository::Repository};

fn fork_input(
    name: &str,
    parent: Option<entity::Uuid>,
) -> (
    files::ActiveModel,
    String,
    entity::file_tokens::SearchTags,
    entity::file_tokens::SearchTags,
    entity::file_tokens::DigestTags,
) {
    let file = CreateFile {
        encrypted_key: Some(name.to_string()),
        encrypted_name: Some(name.to_string()),
        encrypted_thumbnail: None,
        search_tokens_root: None,
        search_tokens_file: None,
        content_tokens_root: None,
        content_tokens_file: None,
        name_hash: Some(name.to_string()),
        mime: Some("text/plain".to_string()),
        size: Some(1),
        chunks: Some(1),
        file_id: parent.map(|id| id.to_string()),
        file_modified_at: None,
        md5: None,
        sha1: None,
        sha256: None,
        blake2b: None,
        digest_tokens_root: None,
        digest_tokens_file: None,
        cipher: None,
        editable: Some(true),
    };
    let (active_model, key, search, content, digests, _, _) = file.into_active_model().unwrap();
    (active_model, key, search, content, digests)
}

fn bad_request(err: error::Error) -> String {
    match err {
        error::Error::BadRequest(message) => message,
        other => panic!("expected BadRequest, got {other:?}"),
    }
}

#[actix_web::test]
async fn fork_rejects_parent_that_is_not_an_owned_directory() {
    let context = Context::mock_sqlite().await;
    let repository = Repository::new(&context.db);
    let user = entity::mock::create_user(&context.db, "owner@test.com", None).await;
    let other = entity::mock::create_user(&context.db, "other@test.com", None).await;

    let source = create_file(&context, &user, "source-note", None, Some("text/plain"))
        .await
        .unwrap();
    let plain = create_file(&context, &user, "not-a-folder", None, Some("text/plain"))
        .await
        .unwrap();
    let other_dir = create_file(&context, &other, "other.dir", None, Some("dir"))
        .await
        .unwrap();

    let before = files::Entity::find().count(&context.db).await.unwrap();
    for (parent, label) in [
        (Some(plain.id), "non-directory"),
        (Some(entity::Uuid::new_v4()), "missing id"),
        (
            Some(other_dir.id),
            "another user's directory the caller cannot see",
        ),
    ] {
        let (active_model, key, search, content, digests) =
            fork_input(&format!("fork-{label}"), parent);
        let err = repository
            .versions(user.id)
            .fork(source.id, 1, active_model, key, (search, content, digests))
            .await
            .unwrap_err();
        assert_eq!(bad_request(err), "parent_directory_not_found", "{label}");
    }
    let after = files::Entity::find().count(&context.db).await.unwrap();
    assert_eq!(before, after, "a refused fork inserts nothing");
}

#[actix_web::test]
async fn fork_into_own_directory_and_root() {
    let context = Context::mock_sqlite().await;
    let repository = Repository::new(&context.db);
    let user = entity::mock::create_user(&context.db, "owner@test.com", None).await;

    let source = create_file(&context, &user, "source-note", None, Some("text/plain"))
        .await
        .unwrap();
    let folder = create_file(&context, &user, "own.dir", None, Some("dir"))
        .await
        .unwrap();

    let (active_model, key, search, content, digests) =
        fork_input("fork-into-folder", Some(folder.id));
    let into_folder = repository
        .versions(user.id)
        .fork(source.id, 1, active_model, key, (search, content, digests))
        .await
        .unwrap();
    let forked = repository
        .by_id(into_folder.new_file_id, user.id)
        .await
        .unwrap();
    assert_eq!(forked.file_id, Some(folder.id));

    let (active_model, key, search, content, digests) = fork_input("fork-into-root", None);
    let into_root = repository
        .versions(user.id)
        .fork(source.id, 1, active_model, key, (search, content, digests))
        .await
        .unwrap();
    let forked = repository
        .by_id(into_root.new_file_id, user.id)
        .await
        .unwrap();
    assert!(forked.file_id.is_none());
}

#[actix_web::test]
async fn fork_falls_back_to_root_when_parent_is_a_shared_directory() {
    let context = Context::mock_sqlite().await;
    let repository = Repository::new(&context.db);
    let user = entity::mock::create_user(&context.db, "owner@test.com", None).await;
    let other = entity::mock::create_user(&context.db, "other@test.com", None).await;

    let shared_dir = create_file(&context, &other, "shared.dir", None, Some("dir"))
        .await
        .unwrap();
    user_files::Entity::insert(user_files::ActiveModel {
        id: ActiveValue::Set(entity::Uuid::new_v4()),
        file_id: ActiveValue::Set(shared_dir.id),
        user_id: ActiveValue::Set(user.id),
        encrypted_key: ActiveValue::Set("wrapped".to_string()),
        is_owner: ActiveValue::Set(false),
        created_at: ActiveValue::Set(0),
        expires_at: ActiveValue::Set(None),
        share_role: ActiveValue::Set("editor".to_string()),
        shared_at: ActiveValue::Set(None),
        shared_by_user_id: ActiveValue::Set(Some(other.id)),
        member_signature: ActiveValue::Set(None),
        member_signed_at: ActiveValue::Set(None),
    })
    .exec_without_returning(&context.db)
    .await
    .unwrap();

    // The caller's own note sits inside the folder shared with them.
    let source = create_file(&context, &user, "source-note", None, Some("text/plain"))
        .await
        .unwrap();
    // Place the caller's note inside the shared folder directly, the way a
    // shared-folder upload stores it.
    files::ActiveModel {
        id: ActiveValue::Set(source.id),
        file_id: ActiveValue::Set(Some(shared_dir.id)),
        ..Default::default()
    }
    .update(&context.db)
    .await
    .unwrap();
    assert_eq!(
        repository.by_id(source.id, user.id).await.unwrap().file_id,
        Some(shared_dir.id)
    );

    let (active_model, key, search, content, digests) =
        fork_input("fork-shared-parent", Some(shared_dir.id));
    let outcome = repository
        .versions(user.id)
        .fork(source.id, 1, active_model, key, (search, content, digests))
        .await
        .unwrap();
    let forked = repository
        .by_id(outcome.new_file_id, user.id)
        .await
        .unwrap();
    assert!(forked.file_id.is_none(), "copy lands in the caller's root");
    assert_eq!(
        files::Entity::find_by_id(outcome.new_file_id)
            .one(&context.db)
            .await
            .unwrap()
            .unwrap()
            .file_id,
        None
    );
}

#[actix_web::test]
async fn fork_falls_back_to_root_when_source_parent_is_no_longer_visible() {
    let context = Context::mock_sqlite().await;
    let repository = Repository::new(&context.db);
    let user = entity::mock::create_user(&context.db, "owner@test.com", None).await;
    let other = entity::mock::create_user(&context.db, "other@test.com", None).await;

    let shared_dir = create_file(&context, &other, "shared.dir", None, Some("dir"))
        .await
        .unwrap();
    user_files::Entity::insert(user_files::ActiveModel {
        id: ActiveValue::Set(entity::Uuid::new_v4()),
        file_id: ActiveValue::Set(shared_dir.id),
        user_id: ActiveValue::Set(user.id),
        encrypted_key: ActiveValue::Set("wrapped".to_string()),
        is_owner: ActiveValue::Set(false),
        created_at: ActiveValue::Set(0),
        expires_at: ActiveValue::Set(None),
        share_role: ActiveValue::Set("editor".to_string()),
        shared_at: ActiveValue::Set(None),
        shared_by_user_id: ActiveValue::Set(Some(other.id)),
        member_signature: ActiveValue::Set(None),
        member_signed_at: ActiveValue::Set(None),
    })
    .exec_without_returning(&context.db)
    .await
    .unwrap();

    let source = create_file(&context, &user, "source-note", None, Some("text/plain"))
        .await
        .unwrap();
    // Place the caller's note inside the shared folder directly, the way a
    // shared-folder upload stores it.
    files::ActiveModel {
        id: ActiveValue::Set(source.id),
        file_id: ActiveValue::Set(Some(shared_dir.id)),
        ..Default::default()
    }
    .update(&context.db)
    .await
    .unwrap();

    // Membership on the folder is gone, but the note still points at it.
    user_files::Entity::delete_many()
        .filter(user_files::Column::FileId.eq(shared_dir.id))
        .filter(user_files::Column::UserId.eq(user.id))
        .exec(&context.db)
        .await
        .unwrap();
    assert!(repository.by_id(shared_dir.id, user.id).await.is_err());

    let (active_model, key, search, content, digests) =
        fork_input("fork-hidden-parent", Some(shared_dir.id));
    let outcome = repository
        .versions(user.id)
        .fork(source.id, 1, active_model, key, (search, content, digests))
        .await
        .unwrap();
    let forked = repository
        .by_id(outcome.new_file_id, user.id)
        .await
        .unwrap();
    assert!(forked.file_id.is_none(), "copy lands in the caller's root");

    // A folder the caller cannot see that is not the source's parent is refused.
    let hidden_dir = create_file(&context, &other, "hidden.dir", None, Some("dir"))
        .await
        .unwrap();
    let (active_model, key, search, content, digests) =
        fork_input("fork-unrelated-hidden", Some(hidden_dir.id));
    let err = repository
        .versions(user.id)
        .fork(source.id, 1, active_model, key, (search, content, digests))
        .await
        .unwrap_err();
    assert_eq!(bad_request(err), "parent_directory_not_found");
}
