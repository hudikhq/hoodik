//! `blob_pins` plus the two nullable holder columns.
//!
//! The live check follows the same rule as `Context::mock_sqlite`: when
//! `TEST_DATABASE_URL` is set it migrates a throwaway Postgres, otherwise
//! in-memory SQLite. This crate cannot call `Context` itself. `context`
//! depends on `migration`.
//!
//! `postgres_add_column_is_metadata_only_not_a_rebuild` renders the ADD COLUMN
//! the migration emits and asserts it does not rebuild the table. Same
//! technique as `postgres_branch_is_metadata_only_not_a_rebuild` in
//! `share_events_rebuild_test`.

use std::time::{SystemTime, UNIX_EPOCH};

use sea_orm_migration::prelude::*;
use sea_orm_migration::sea_orm::{
    ConnectionTrait, Database, DatabaseBackend, DatabaseConnection, Statement,
};
use sea_orm_migration::MigratorTrait;

use crate::m20230409_091730_create_files::Files;
use crate::m20260418_000002_create_file_versions::FileVersions;
use crate::m20261204_000001_create_blob_pins::blob_pin_id_column;
use crate::Migrator;

const IDX_BLOB_PINS_STORAGE_VERSION: &str = "idx_blob_pins_storage_file_version";

/// Same selection as `context::Context::mock_db_connection`.
async fn connect() -> DatabaseConnection {
    match std::env::var("TEST_DATABASE_URL") {
        Ok(admin_url) => fresh_postgres(&admin_url).await,
        Err(_) => Database::connect("sqlite::memory:?mode=rwc")
            .await
            .expect("in-memory sqlite"),
    }
}

async fn fresh_postgres(admin_url: &str) -> DatabaseConnection {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("clock")
        .as_nanos();
    let db_name = format!("hoodik_test_blob_pins_{nanos}");
    let admin = Database::connect(admin_url)
        .await
        .expect("connect to TEST_DATABASE_URL");
    let backend = admin.get_database_backend();
    admin
        .execute(Statement::from_string(
            backend,
            format!(r#"CREATE DATABASE "{db_name}""#),
        ))
        .await
        .expect("create throwaway database");

    let (before_query, query) = match admin_url.split_once('?') {
        Some((body, query)) => (body, Some(query)),
        None => (admin_url, None),
    };
    let slash = before_query
        .rfind('/')
        .expect("TEST_DATABASE_URL has a database path");
    let mut target = format!("{}{db_name}", &before_query[..=slash]);
    if let Some(query) = query {
        target.push('?');
        target.push_str(query);
    }
    Database::connect(&target)
        .await
        .expect("connect to throwaway database")
}

async fn one(db: &DatabaseConnection, sql: &str) -> sea_orm_migration::sea_orm::QueryResult {
    db.query_one(Statement::from_string(
        db.get_database_backend(),
        sql.to_owned(),
    ))
    .await
    .unwrap_or_else(|e| panic!("query failed: {sql}\n{e}"))
    .unwrap_or_else(|| panic!("query returned no row: {sql}"))
}

fn assert_add_column_is_not_a_rebuild(sql: &str) {
    let upper = sql.to_uppercase();
    assert!(upper.contains("ADD COLUMN"), "must add a column: {sql}");
    assert!(upper.contains(" NULL"), "column must be nullable: {sql}");
    assert!(
        !upper.contains("NOT NULL"),
        "a NOT NULL add rewrites older SQLite and is not metadata-only: {sql}"
    );
    assert!(
        !upper.contains("DEFAULT"),
        "a non-NULL default rewrites the table and changes old rows: {sql}"
    );
    for forbidden in ["CREATE TABLE", "INSERT INTO", "DROP TABLE", "RENAME"] {
        assert!(
            !upper.contains(forbidden),
            "ADD COLUMN must not rebuild the table (found {forbidden}): {sql}"
        );
    }
}

/// Renders the Postgres ADD COLUMN (no inline FK) and the SQLite ADD COLUMN
/// (inline REFERENCES, still nullable, still no default).
#[test]
fn postgres_add_column_is_metadata_only_not_a_rebuild() {
    for sql in [
        Table::alter()
            .table(Files::Table)
            .add_column(blob_pin_id_column(false))
            .to_string(PostgresQueryBuilder),
        Table::alter()
            .table(FileVersions::Table)
            .add_column(blob_pin_id_column(false))
            .to_string(PostgresQueryBuilder),
    ] {
        assert_add_column_is_not_a_rebuild(&sql);
        assert!(
            !sql.to_uppercase().contains("REFERENCES"),
            "postgres ADD COLUMN stays a bare nullable column; the FK is its own statement: {sql}"
        );
    }

    for sql in [
        Table::alter()
            .table(Files::Table)
            .add_column(blob_pin_id_column(true))
            .to_string(SqliteQueryBuilder),
        Table::alter()
            .table(FileVersions::Table)
            .add_column(blob_pin_id_column(true))
            .to_string(SqliteQueryBuilder),
    ] {
        assert_add_column_is_not_a_rebuild(&sql);
        let upper = sql.to_uppercase();
        assert!(
            upper.contains("REFERENCES") && upper.contains("ON DELETE RESTRICT"),
            "sqlite encodes the FK inline because it cannot ADD CONSTRAINT: {sql}"
        );
    }
}

#[async_std::test]
async fn blob_pins_exists_and_holder_columns_are_nullable_without_a_default() {
    let db = connect().await;
    Migrator::up(&db, None).await.expect("migrate");
    let backend = db.get_database_backend();

    match backend {
        DatabaseBackend::Sqlite => {
            let table = one(
                &db,
                "SELECT name FROM sqlite_master WHERE type = 'table' AND name = 'blob_pins'",
            )
            .await;
            assert_eq!(table.try_get::<String>("", "name").unwrap(), "blob_pins");

            let index = one(
                &db,
                &format!(
                    "SELECT name FROM sqlite_master WHERE type = 'index' AND name = '{IDX_BLOB_PINS_STORAGE_VERSION}'"
                ),
            )
            .await;
            assert_eq!(
                index.try_get::<String>("", "name").unwrap(),
                IDX_BLOB_PINS_STORAGE_VERSION
            );

            let covering = one(
                &db,
                &format!(
                    "SELECT il.name AS name \
                     FROM pragma_index_list('blob_pins') il \
                     WHERE il.\"unique\" = 1 AND il.name = '{IDX_BLOB_PINS_STORAGE_VERSION}' \
                       AND EXISTS (SELECT 1 FROM pragma_index_info(il.name) WHERE name = 'storage_file_id') \
                       AND EXISTS (SELECT 1 FROM pragma_index_info(il.name) WHERE name = 'version')"
                ),
            )
            .await;
            assert_eq!(
                covering.try_get::<String>("", "name").unwrap(),
                IDX_BLOB_PINS_STORAGE_VERSION
            );

            for table_name in ["files", "file_versions"] {
                assert_sqlite_nullable_no_default(&db, table_name).await;
            }
        }
        DatabaseBackend::Postgres => {
            let table = one(
                &db,
                "SELECT table_name FROM information_schema.tables \
                 WHERE table_schema = 'public' AND table_name = 'blob_pins'",
            )
            .await;
            assert_eq!(
                table.try_get::<String>("", "table_name").unwrap(),
                "blob_pins"
            );

            let indexes = db
                .query_all(Statement::from_string(
                    backend,
                    "SELECT indexdef FROM pg_indexes \
                     WHERE schemaname = 'public' AND tablename = 'blob_pins'"
                        .to_owned(),
                ))
                .await
                .expect("list blob_pins indexes");
            let defs: Vec<String> = indexes
                .iter()
                .map(|row| row.try_get::<String>("", "indexdef").unwrap())
                .collect();
            assert!(
                defs.iter().any(|def| {
                    let lower = def.to_lowercase();
                    lower.contains(IDX_BLOB_PINS_STORAGE_VERSION)
                        && lower.contains("unique")
                        && lower.contains("storage_file_id")
                        && lower.contains("version")
                }),
                "missing unique (storage_file_id, version): {defs:?}"
            );

            for table_name in ["files", "file_versions"] {
                assert_postgres_nullable_no_default(&db, table_name).await;
            }
        }
        other => panic!("unexpected backend {other:?}"),
    }
}

async fn assert_sqlite_nullable_no_default(db: &DatabaseConnection, table: &str) {
    let row = one(
        db,
        &format!(
            "SELECT \"notnull\" AS is_not_null, \"dflt_value\" AS default_value \
             FROM pragma_table_info('{table}') WHERE name = 'blob_pin_id'"
        ),
    )
    .await;
    assert_eq!(
        row.try_get::<i32>("", "is_not_null").unwrap(),
        0,
        "{table}.blob_pin_id must be nullable"
    );
    assert!(
        row.try_get::<Option<String>>("", "default_value")
            .unwrap()
            .is_none(),
        "{table}.blob_pin_id must have no default"
    );
}

async fn assert_postgres_nullable_no_default(db: &DatabaseConnection, table: &str) {
    let row = one(
        db,
        &format!(
            "SELECT is_nullable, column_default \
             FROM information_schema.columns \
             WHERE table_schema = 'public' AND table_name = '{table}' \
               AND column_name = 'blob_pin_id'"
        ),
    )
    .await;
    assert_eq!(
        row.try_get::<String>("", "is_nullable").unwrap(),
        "YES",
        "{table}.blob_pin_id must be nullable"
    );
    assert!(
        row.try_get::<Option<String>>("", "column_default")
            .unwrap()
            .is_none(),
        "{table}.blob_pin_id must have no default"
    );
}
