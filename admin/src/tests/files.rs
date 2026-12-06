use context::Context;

#[async_std::test]
async fn test_file_stats() {
    let context = Context::mock_sqlite().await;
    let repository = super::get_repo(&context).await;
    super::get_users(&context).await;

    let user = entity::mock::create_user(&context.db, "eleven@test.com", None).await;

    entity::mock::create_file(&context.db, &user, "one", "application/json", None).await; // 100b
    entity::mock::create_file(&context.db, &user, "one", "application/json", None).await; // 100b

    entity::mock::create_file(&context.db, &user, "one", "image/png", None).await; // 100b
    entity::mock::create_file(&context.db, &user, "one", "image/png", None).await; // 100b

    entity::mock::create_file(&context.db, &user, "one", "dir", None).await; // 0b

    let stats = repository.files().stats().await.unwrap();
    assert_eq!(stats.len(), 1);
    assert_eq!(stats[0].mime, "all");
    assert_eq!(stats[0].count, 4);
    assert_eq!(stats[0].size, 400);

    let stats = repository.files().stats_for(user.id).await.unwrap();
    assert_eq!(stats.len(), 1);
    assert_eq!(stats[0].mime, "all");
    assert_eq!(stats[0].count, 4);
    assert_eq!(stats[0].size, 400);

    let empty = entity::mock::create_user(&context.db, "empty@test.com", None).await;
    let stats = repository.files().stats_for(empty.id).await.unwrap();
    assert!(stats.is_empty());
}
