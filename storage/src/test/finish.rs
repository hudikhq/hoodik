//! `Manage::finish` must be idempotent for a given edit.
//!
//! The upload routes load the file, store a chunk, list the stored chunks and
//! call `finish` when the list is complete. Two requests carrying the last
//! chunks of the same edit can both see the list complete and both call
//! `finish` with the same view of the file, taken before either of them
//! committed. These tests replay the second call deterministically: the first
//! `finish` commits, then `finish` runs again with the stale view.

use context::Context;
use entity::{
    file_versions, files, ActiveModelTrait, ActiveValue, ColumnTrait, EntityTrait, PaginatorTrait,
    QueryFilter, TransactionTrait, Uuid,
};

use crate::{
    data::{app_file::AppFile, replace_content::ValidatedReplaceContent},
    mock::create_file,
    repository::Repository,
};

const MAX_VERSIONS: usize = 30;

fn replacement(id: Uuid, size: i64, chunks: i64) -> ValidatedReplaceContent {
    ValidatedReplaceContent {
        _id: id,
        size,
        chunks,
        encrypted_name: None,
        encrypted_thumbnail: None,
        search_tags: Default::default(),
        force: false,
    }
}

async fn editable_file(context: &Context, user: &entity::users::Model) -> AppFile {
    let file = create_file(context, user, "note.md", None, Some("text/markdown"))
        .await
        .unwrap();
    files::ActiveModel {
        id: ActiveValue::Set(file.id),
        editable: ActiveValue::Set(true),
        finished_upload_at: ActiveValue::Set(Some(1)),
        ..Default::default()
    }
    .update(&context.db)
    .await
    .unwrap();
    file
}

/// Starts an edit and returns the file as an upload request sees it.
async fn start_edit(context: &Context, user_id: Uuid, file_id: Uuid, size: i64) -> AppFile {
    Repository::new(&context.db)
        .manage(user_id)
        .replace_content(file_id, replacement(file_id, size, 1))
        .await
        .unwrap();
    Repository::new(&context.db)
        .by_id(file_id, user_id)
        .await
        .unwrap()
}

async fn finish(context: &Context, user_id: Uuid, view: &AppFile) -> AppFile {
    let txn = context.db.begin().await.unwrap();
    let (file, _) = Repository::new(&txn)
        .manage(user_id)
        .finish(view, MAX_VERSIONS)
        .await
        .unwrap();
    txn.commit().await.unwrap();
    file
}

async fn row(context: &Context, file_id: Uuid) -> files::Model {
    files::Entity::find_by_id(file_id)
        .one(&context.db)
        .await
        .unwrap()
        .unwrap()
}

async fn history(context: &Context, file_id: Uuid) -> Vec<i32> {
    let mut versions: Vec<i32> = file_versions::Entity::find()
        .filter(file_versions::Column::FileId.eq(file_id))
        .all(&context.db)
        .await
        .unwrap()
        .into_iter()
        .map(|v| v.version)
        .collect();
    versions.sort_unstable();
    versions
}

async fn set_sha256(context: &Context, file_id: Uuid, sha256: &str) {
    files::ActiveModel {
        id: ActiveValue::Set(file_id),
        sha256: ActiveValue::Set(Some(sha256.to_string())),
        ..Default::default()
    }
    .update(&context.db)
    .await
    .unwrap();
}

/// The plain race: both requests finish the same edit. The second call must
/// succeed and change nothing, instead of failing on the history index.
#[actix_web::test]
async fn a_second_finish_of_the_same_edit_is_a_no_op() {
    let context = Context::mock_sqlite().await;
    let user = entity::mock::create_user(&context.db, "first@test.com", None).await;
    let file = editable_file(&context, &user).await;

    let view = start_edit(&context, user.id, file.id, 42).await;
    assert_eq!(view.pending_version, Some(2));

    let first = finish(&context, user.id, &view).await;
    assert_eq!(first.active_version, 2);
    assert_eq!(first.pending_version, None);
    let after_first = row(&context, file.id).await;

    let second = finish(&context, user.id, &view).await;
    assert_eq!(second.active_version, 2);
    assert_eq!(second.pending_version, None);
    assert_eq!(history(&context, file.id).await, vec![1]);
    assert_eq!(
        row(&context, file.id).await,
        after_first,
        "a repeated finish must not touch the file row"
    );
}

/// The client submits the new version's hashes right after the save. A
/// straggling finish of that same save must not wipe them.
#[actix_web::test]
async fn a_late_finish_keeps_the_hashes_of_the_new_version() {
    let context = Context::mock_sqlite().await;
    let user = entity::mock::create_user(&context.db, "first@test.com", None).await;
    let file = editable_file(&context, &user).await;

    let view = start_edit(&context, user.id, file.id, 42).await;
    finish(&context, user.id, &view).await;
    set_sha256(&context, file.id, "hash-of-version-2").await;

    // The owner deletes the snapshot of version 1 in the meantime, so the
    // history index no longer stands in the way of the stale call.
    Repository::new(&context.db)
        .versions(user.id)
        .delete(file.id, 1)
        .await
        .unwrap();

    finish(&context, user.id, &view).await;

    assert_eq!(
        row(&context, file.id).await.sha256.as_deref(),
        Some("hash-of-version-2"),
        "the hashes of the active version must survive"
    );
    assert!(
        history(&context, file.id).await.is_empty(),
        "a deleted snapshot must not be recreated"
    );
}

/// A stale finish that runs after the next edit has started must not close
/// that edit: its pending version and declared size stay as they are.
#[actix_web::test]
async fn a_late_finish_does_not_close_the_next_edit() {
    let context = Context::mock_sqlite().await;
    let user = entity::mock::create_user(&context.db, "first@test.com", None).await;
    let file = editable_file(&context, &user).await;

    let first_edit = start_edit(&context, user.id, file.id, 42).await;
    finish(&context, user.id, &first_edit).await;
    Repository::new(&context.db)
        .versions(user.id)
        .delete(file.id, 1)
        .await
        .unwrap();

    let next = start_edit(&context, user.id, file.id, 77).await;
    assert_eq!(next.pending_version, Some(3));

    finish(&context, user.id, &first_edit).await;

    let current = row(&context, file.id).await;
    assert_eq!(current.active_version, 2);
    assert_eq!(
        current.pending_version,
        Some(3),
        "the next edit must stay open"
    );
    assert_eq!(current.pending_size, Some(77));
    assert!(history(&context, file.id).await.is_empty());
}

/// The normal path is unchanged: one finish per edit, one snapshot each.
#[actix_web::test]
async fn consecutive_edits_each_snapshot_once() {
    let context = Context::mock_sqlite().await;
    let user = entity::mock::create_user(&context.db, "first@test.com", None).await;
    let file = editable_file(&context, &user).await;

    for (i, size) in [10, 20, 30].into_iter().enumerate() {
        let view = start_edit(&context, user.id, file.id, size).await;
        let done = finish(&context, user.id, &view).await;
        assert_eq!(done.active_version, i as i32 + 2);
        assert_eq!(done.size, Some(size));
        assert_eq!(done.pending_version, None);
    }
    assert_eq!(history(&context, file.id).await, vec![1, 2, 3]);
    assert_eq!(
        file_versions::Entity::find()
            .filter(file_versions::Column::FileId.eq(file.id))
            .count(&context.db)
            .await
            .unwrap(),
        3
    );
}

/// Finishing a brand-new file keeps its existing behaviour.
#[actix_web::test]
async fn finishing_a_new_file_stamps_it() {
    let context = Context::mock_sqlite().await;
    let user = entity::mock::create_user(&context.db, "first@test.com", None).await;
    let file = create_file(&context, &user, "photo.jpg", None, Some("image/jpeg"))
        .await
        .unwrap();

    let done = finish(&context, user.id, &file).await;
    assert!(done.finished_upload_at.is_some());
    assert_eq!(done.chunks_stored, done.chunks);
    assert!(history(&context, file.id).await.is_empty());
}

/// An edit restarted with `force = true` abandons the previous pending
/// version. A late finish of the abandoned edit must not make it active.
#[actix_web::test]
async fn a_late_finish_of_an_abandoned_edit_changes_nothing() {
    let context = Context::mock_sqlite().await;
    let user = entity::mock::create_user(&context.db, "first@test.com", None).await;
    let file = editable_file(&context, &user).await;

    let abandoned = start_edit(&context, user.id, file.id, 42).await;
    assert_eq!(abandoned.pending_version, Some(2));

    let mut restart = replacement(file.id, 77, 1);
    restart.force = true;
    Repository::new(&context.db)
        .manage(user.id)
        .replace_content(file.id, restart)
        .await
        .unwrap();
    let restarted = row(&context, file.id).await;
    assert_eq!(restarted.pending_version, Some(3));

    finish(&context, user.id, &abandoned).await;

    assert_eq!(
        row(&context, file.id).await,
        restarted,
        "the abandoned edit must not become active, and the restarted one must stay open"
    );
    assert!(history(&context, file.id).await.is_empty());
}
