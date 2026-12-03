//! `links.cipher` is an additive nullable column. NULL means a legacy
//! Ascon-128a link. The column has no default, so applying the migration
//! does not rewrite existing rows.
//!
//! SQLite executes up and down. Postgres is asserted from the SQL the
//! migration emits (metadata-only `ADD COLUMN` / `DROP COLUMN`, no
//! `DEFAULT`), and executed too when `TEST_DATABASE_URL` is set — the same
//! switch the integration suite uses.

use sea_orm_migration::prelude::*;
use sea_orm_migration::sea_orm::{
    ConnectOptions, Database, DatabaseBackend, DatabaseConnection, Statement,
};

use crate::m20261205_000001_alter_links_add_cipher::{add_cipher, drop_cipher};
use crate::Migrator;

const USER: &str = "aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaa1";
const FILE: &str = "bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbbb1";
const LINK: &str = "cccccccc-cccc-4ccc-8ccc-ccccccccccc1";

fn target_index() -> usize {
    Migrator::migrations()
        .iter()
        .position(|m| m.name().contains("alter_links_add_cipher"))
        .expect("m20261205_000001_alter_links_add_cipher must be registered")
}

struct CipherColumn {
    nullable: bool,
    default: Option<String>,
}

async fn connect_sqlite() -> DatabaseConnection {
    let mut opt = ConnectOptions::new("sqlite:file:links_cipher?mode=memory&cache=shared");
    opt.max_connections(1).min_connections(1);
    let db = Database::connect(opt).await.expect("in-memory sqlite connect");
    db.execute_unprepared("PRAGMA foreign_keys = ON;")
        .await
        .expect("enable foreign keys");
    db
}

async fn exec(db: &DatabaseConnection, sql: &str) {
    db.execute_unprepared(sql)
        .await
        .unwrap_or_else(|e| panic!("statement failed: {sql}\n{e}"));
}

fn backend_of(db: &DatabaseConnection) -> DatabaseBackend {
    db.get_database_backend()
}

async fn seed(db: &DatabaseConnection) {
    exec(
        db,
        &format!(
            "INSERT INTO users (id, email, created_at, updated_at) VALUES ('{USER}', 'link@example.com', 1, 1)"
        ),
    )
    .await;
    exec(
        db,
        &format!(
            "INSERT INTO files (id, name_hash, encrypted_name, mime, file_modified_at, created_at) \
             VALUES ('{FILE}', 'nh', 'en', 'text/plain', 100, 100)"
        ),
    )
    .await;
    exec(
        db,
        &format!(
            "INSERT INTO links (id, user_id, file_id, signature, downloads, encrypted_name, encrypted_link_key, created_at) \
             VALUES ('{LINK}', '{USER}', '{FILE}', 'sig', 0, 'kept-name', 'wrapped', 50)"
        ),
    )
    .await;
}

async fn cipher_column(db: &DatabaseConnection) -> Option<CipherColumn> {
    match backend_of(db) {
        DatabaseBackend::Sqlite => {
            let rows = db
                .query_all(Statement::from_string(
                    DatabaseBackend::Sqlite,
                    "PRAGMA table_info(links)".to_owned(),
                ))
                .await
                .expect("pragma table_info");
            for row in rows {
                let name: String = row.try_get("", "name").unwrap();
                if name != "cipher" {
                    continue;
                }
                let notnull: i32 = row.try_get("", "notnull").unwrap();
                let default: Option<String> = row.try_get("", "dflt_value").unwrap();
                return Some(CipherColumn {
                    nullable: notnull == 0,
                    default,
                });
            }
            None
        }
        DatabaseBackend::Postgres => {
            let rows = db
                .query_all(Statement::from_string(
                    DatabaseBackend::Postgres,
                    "SELECT is_nullable, column_default FROM information_schema.columns \
                     WHERE table_schema = 'public' AND table_name = 'links' AND column_name = 'cipher'"
                        .to_owned(),
                ))
                .await
                .expect("information_schema");
            let Some(row) = rows.into_iter().next() else {
                return None;
            };
            let nullable: String = row.try_get("", "is_nullable").unwrap();
            let default: Option<String> = row.try_get("", "column_default").unwrap();
            Some(CipherColumn {
                nullable: nullable == "YES",
                default,
            })
        }
        other => panic!("unsupported backend {other:?}"),
    }
}

async fn encrypted_name(db: &DatabaseConnection) -> String {
    let backend = backend_of(db);
    let row = db
        .query_one(Statement::from_string(
            backend,
            format!("SELECT encrypted_name FROM links WHERE id = '{LINK}'"),
        ))
        .await
        .expect("select name")
        .expect("link row");
    row.try_get("", "encrypted_name").unwrap()
}

async fn stored_cipher(db: &DatabaseConnection) -> Option<String> {
    let backend = backend_of(db);
    let row = db
        .query_one(Statement::from_string(
            backend,
            format!("SELECT cipher FROM links WHERE id = '{LINK}'"),
        ))
        .await
        .expect("select cipher")
        .expect("link row");
    row.try_get("", "cipher").unwrap()
}

/// Up adds a nullable column with no default and leaves the seeded row NULL.
/// Down drops the column and keeps the rest of the row. Up again does not
/// backfill.
async fn exercise(db: &DatabaseConnection) {
    Migrator::up(db, Some(target_index() as u32))
        .await
        .expect("migrate up to just before links.cipher");
    seed(db).await;
    assert!(
        cipher_column(db).await.is_none(),
        "cipher does not exist on the previous schema"
    );
    assert_eq!(encrypted_name(db).await, "kept-name");

    Migrator::up(db, Some(1))
        .await
        .expect("add links.cipher");

    let column = cipher_column(db).await.expect("cipher column exists");
    assert!(column.nullable, "cipher must be nullable");
    assert!(
        column.default.is_none(),
        "cipher must have no default, got {:?}",
        column.default
    );
    assert_eq!(encrypted_name(db).await, "kept-name");
    assert!(
        stored_cipher(db).await.is_none(),
        "a row that predates the column stays NULL"
    );

    exec(
        db,
        &format!("UPDATE links SET cipher = 'aegis256' WHERE id = '{LINK}'"),
    )
    .await;
    assert_eq!(stored_cipher(db).await.as_deref(), Some("aegis256"));

    Migrator::down(db, Some(1))
        .await
        .expect("drop links.cipher");
    assert!(
        cipher_column(db).await.is_none(),
        "down() drops the column"
    );
    assert_eq!(
        encrypted_name(db).await,
        "kept-name",
        "down() keeps the rest of the row"
    );

    Migrator::up(db, Some(1))
        .await
        .expect("re-add links.cipher");
    assert!(
        stored_cipher(db).await.is_none(),
        "adding the column again does not backfill the dropped value"
    );
}

#[async_std::test]
async fn sqlite_up_down_adds_nullable_cipher_without_rewriting_rows() {
    let db = connect_sqlite().await;
    exercise(&db).await;
}

/// Live Postgres, only when the integration suite's database URL is set.
#[async_std::test]
async fn postgres_up_down_when_test_database_url_is_set() {
    let Ok(admin_url) = std::env::var("TEST_DATABASE_URL") else {
        return;
    };

    let name = format!(
        "hoodik_link_cipher_{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("clock")
            .as_nanos()
    );
    let admin = Database::connect(&admin_url)
        .await
        .expect("connect to TEST_DATABASE_URL");
    admin
        .execute(Statement::from_string(
            admin.get_database_backend(),
            format!(r#"CREATE DATABASE "{name}""#),
        ))
        .await
        .expect("create throwaway database");

    let (scheme, rest) = admin_url.split_once("://").expect("url scheme");
    let (authority, path) = rest.split_once('/').expect("url path");
    let query = path
        .split_once('?')
        .map(|(_, q)| format!("?{q}"))
        .unwrap_or_default();
    let db = Database::connect(format!("{scheme}://{authority}/{name}{query}"))
        .await
        .expect("connect to throwaway database");

    exercise(&db).await;
    drop(db);

    admin
        .execute(Statement::from_string(
            admin.get_database_backend(),
            format!(r#"DROP DATABASE "{name}""#),
        ))
        .await
        .ok();
}

/// The statements the migration runs. No `DEFAULT` and no `NOT NULL`, on
/// either backend — a default would rewrite every existing row.
#[test]
fn add_column_sql_is_nullable_without_default() {
    for sql in [
        add_cipher().to_string(PostgresQueryBuilder),
        add_cipher().to_string(SqliteQueryBuilder),
    ] {
        let upper = sql.to_uppercase();
        assert!(
            upper.contains("ADD COLUMN") && upper.contains("CIPHER"),
            "expected an additive cipher column: {sql}"
        );
        assert!(
            !upper.contains("NOT NULL"),
            "cipher must stay nullable: {sql}"
        );
        assert!(
            !upper.contains("DEFAULT"),
            "cipher must have no default: {sql}"
        );
    }

    for sql in [
        drop_cipher().to_string(PostgresQueryBuilder),
        drop_cipher().to_string(SqliteQueryBuilder),
    ] {
        let upper = sql.to_uppercase();
        assert!(
            upper.contains("DROP COLUMN") && upper.contains("CIPHER"),
            "down() must drop the column: {sql}"
        );
    }
}
