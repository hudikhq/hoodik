use crate::{data::query::Query, mock::create_file, repository::Repository};
use context::Context;

#[actix_web::test]
async fn create_recursive_mess_to_test_move_many() {
    let context = Context::mock_sqlite().await;
    let repository = Repository::new(&context.db);
    let user = entity::mock::create_user(&context.db, "first@test.com", None).await;

    let mut manual = vec![];

    let dir = create_file(&context, &user, "root.dir", None, Some("dir"))
        .await
        .unwrap();
    let dir_id = dir.id;
    manual.push(dir);

    let file = create_file(
        &context,
        &user,
        "root.json1",
        None,
        Some("application/json"),
    )
    .await
    .unwrap();
    manual.push(file);

    let file = create_file(
        &context,
        &user,
        "root.json2",
        None,
        Some("application/json"),
    )
    .await
    .unwrap();
    let _file2_id = file.id;
    manual.push(file);

    let file = create_file(
        &context,
        &user,
        "root.json3",
        None,
        Some("application/json"),
    )
    .await
    .unwrap();
    manual.push(file);

    let file = create_file(
        &context,
        &user,
        "root.json4",
        None,
        Some("application/json"),
    )
    .await
    .unwrap();
    manual.push(file);

    let dir = create_file(&context, &user, "root.dir.dir2", Some(dir_id), Some("dir"))
        .await
        .unwrap();
    let dir2_id = dir.id;
    manual.push(dir);

    let dir3 = create_file(
        &context,
        &user,
        "root.dir.dir2.dir3",
        Some(dir2_id),
        Some("dir"),
    )
    .await
    .unwrap();
    manual.push(dir3);

    let ids = manual.iter().map(|f| f.id).collect::<Vec<_>>();

    let moved = repository
        .manage(user.id)
        .move_many(ids.clone(), None)
        .await
        .unwrap();

    for file in manual.iter() {
        assert!(file.is_owner);
    }

    assert_ne!(moved, 0);

    assert_eq!(manual.len(), moved as usize);

    let moved = repository
        .manage(user.id)
        .find(Query {
            dir_id: None,
            ..Default::default()
        })
        .await
        .unwrap()
        .children;

    assert_eq!(moved.len(), manual.len());

    for file in moved.iter() {
        assert!(file.file_id.is_none());
    }
}

fn bad_request(err: error::Error) -> String {
    match err {
        error::Error::BadRequest(message) => message,
        other => panic!("expected BadRequest, got {other:?}"),
    }
}

async fn parent_of<C: entity::ConnectionTrait>(
    repository: &Repository<'_, C>,
    user: entity::Uuid,
    id: entity::Uuid,
) -> Option<entity::Uuid> {
    repository.by_id(id, user).await.unwrap().file_id
}

#[actix_web::test]
async fn move_many_rejects_destinations_that_are_not_an_owned_directory() {
    use entity::{user_files, ActiveValue, EntityTrait};

    let context = Context::mock_sqlite().await;
    let repository = Repository::new(&context.db);
    let user = entity::mock::create_user(&context.db, "owner@test.com", None).await;
    let other = entity::mock::create_user(&context.db, "other@test.com", None).await;

    let file = create_file(&context, &user, "movable", None, Some("text/plain"))
        .await
        .unwrap();
    let plain = create_file(&context, &user, "not-a-folder", None, Some("text/plain"))
        .await
        .unwrap();
    let hidden_dir = create_file(&context, &other, "hidden.dir", None, Some("dir"))
        .await
        .unwrap();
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
        share_role: ActiveValue::Set("reader".to_string()),
        shared_at: ActiveValue::Set(None),
        shared_by_user_id: ActiveValue::Set(Some(other.id)),
        member_signature: ActiveValue::Set(None),
        member_signed_at: ActiveValue::Set(None),
    })
    .exec_without_returning(&context.db)
    .await
    .unwrap();

    let cases = [
        (plain.id, "non-directory"),
        (entity::Uuid::new_v4(), "missing id"),
        (hidden_dir.id, "directory the caller has no row for"),
        (shared_dir.id, "directory the caller does not own"),
    ];
    for (dest, label) in cases {
        let err = repository
            .manage(user.id)
            .move_many(vec![file.id], Some(dest))
            .await
            .unwrap_err();
        assert_eq!(bad_request(err), "parent_directory_not_found", "{label}");
    }

    assert!(parent_of(&repository, user.id, file.id).await.is_none());
}

#[actix_web::test]
async fn move_many_rejects_cycle_and_self_move() {
    let context = Context::mock_sqlite().await;
    let repository = Repository::new(&context.db);
    let user = entity::mock::create_user(&context.db, "owner@test.com", None).await;

    let folder_a = create_file(&context, &user, "a.dir", None, Some("dir"))
        .await
        .unwrap();
    let folder_b = create_file(&context, &user, "b.dir", Some(folder_a.id), Some("dir"))
        .await
        .unwrap();
    let folder_c = create_file(&context, &user, "c.dir", Some(folder_b.id), Some("dir"))
        .await
        .unwrap();

    let err = repository
        .manage(user.id)
        .move_many(vec![folder_a.id], Some(folder_a.id))
        .await
        .unwrap_err();
    assert_eq!(bad_request(err), "cannot_move_to_itself");

    let err = repository
        .manage(user.id)
        .move_many(vec![folder_a.id], Some(folder_c.id))
        .await
        .unwrap_err();
    assert_eq!(bad_request(err), "cannot_move_into_own_subtree");
    assert!(parent_of(&repository, user.id, folder_a.id).await.is_none());
    assert_eq!(
        parent_of(&repository, user.id, folder_c.id).await,
        Some(folder_b.id)
    );
}

#[actix_web::test]
async fn move_many_moves_into_own_directory_and_back_to_root() {
    let context = Context::mock_sqlite().await;
    let repository = Repository::new(&context.db);
    let user = entity::mock::create_user(&context.db, "owner@test.com", None).await;

    let folder = create_file(&context, &user, "dest.dir", None, Some("dir"))
        .await
        .unwrap();
    let file = create_file(&context, &user, "movable", None, Some("text/plain"))
        .await
        .unwrap();

    let moved = repository
        .manage(user.id)
        .move_many(vec![file.id], Some(folder.id))
        .await
        .unwrap();
    assert_eq!(moved, 1);
    assert_eq!(
        parent_of(&repository, user.id, file.id).await,
        Some(folder.id)
    );

    let moved = repository
        .manage(user.id)
        .move_many(vec![file.id], None)
        .await
        .unwrap();
    assert_eq!(moved, 1);
    assert!(parent_of(&repository, user.id, file.id).await.is_none());
}
