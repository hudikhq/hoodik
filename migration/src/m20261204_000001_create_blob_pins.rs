use sea_orm_migration::prelude::*;
use sea_orm_migration::sea_orm::DatabaseBackend;

use crate::m20230409_091730_create_files::Files;
use crate::m20260418_000002_create_file_versions::FileVersions;

/// Name for a set of object keys that already exist. Not a new directory.
///
/// `storage_file_id` is the uuid already baked into the object name. It is
/// not a foreign key to `files.id`: the source row may disappear while a
/// fork still holds the pin. `layout` is frozen at insert (`legacy` or
/// `versioned`) so later IO does not probe again. There is no
/// `relocated_prefix` column.
///
/// `files.blob_pin_id` and `file_versions.blob_pin_id` are nullable and
/// have no default other than NULL. NULL is the old format: bytes live at
/// that row's own file id. This migration does not UPDATE or backfill.
///
/// `down()` drops the indexes, the two columns, and this table. That is
/// only safe while no `blob_pins` row exists. After a pin has been written,
/// a binary that does not know `blob_pin_id` will `purge_all` a deleted
/// source and take every fork with it. Rollback from that point is a
/// forward fix, never `down()`. Do not run `down()` to clean up a database
/// that has pins.
#[derive(DeriveMigrationName)]
pub(crate) struct Migration;

const IDX_BLOB_PINS_STORAGE_VERSION: &str = "idx_blob_pins_storage_file_version";
const IDX_FILES_BLOB_PIN: &str = "idx_files_blob_pin_id";
const IDX_FILE_VERSIONS_BLOB_PIN: &str = "idx_file_versions_blob_pin_id";
const FK_FILES_BLOB_PIN: &str = "fk_files_blob_pin_id";
const FK_FILE_VERSIONS_BLOB_PIN: &str = "fk_file_versions_blob_pin_id";

/// Nullable `blob_pin_id`. No DEFAULT and no NOT NULL, so Postgres 11+ and
/// SQLite both treat the ADD COLUMN as a catalog change.
///
/// SQLite cannot `ALTER TABLE` to add a constraint later (`create_foreign_key`
/// is unsupported and the query builder panics). An inline `REFERENCES` on a
/// nullable ADD COLUMN, whose default is NULL, is valid there, so the FK is
/// part of the column definition on SQLite only.
///
/// Postgres gets a bare ADD COLUMN. The `ON DELETE RESTRICT` constraint is a
/// following statement, which keeps this ADD COLUMN free of a table rewrite.
pub(crate) fn blob_pin_id_column(sqlite: bool) -> ColumnDef {
    let mut column = ColumnDef::new(Alias::new("blob_pin_id"));
    column.uuid().null();
    if sqlite {
        column.extra("REFERENCES blob_pins(id) ON DELETE RESTRICT ON UPDATE NO ACTION");
    }
    column
}

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        let sqlite = manager.get_database_backend() == DatabaseBackend::Sqlite;

        manager
            .create_table(
                Table::create()
                    .table(BlobPins::Table)
                    .if_not_exists()
                    .col(ColumnDef::new(BlobPins::Id).uuid().not_null().primary_key())
                    // Path component of the existing object name. Not a FK.
                    .col(ColumnDef::new(BlobPins::StorageFileId).uuid().not_null())
                    // Timestamp already baked into legacy flat names.
                    .col(
                        ColumnDef::new(BlobPins::StorageCreatedAt)
                            .big_integer()
                            .not_null(),
                    )
                    // Version directory, or 1 for a flat file.
                    .col(ColumnDef::new(BlobPins::Version).integer().not_null())
                    // "legacy" or "versioned", frozen at insert.
                    .col(ColumnDef::new(BlobPins::Layout).string_len(16).not_null())
                    .col(ColumnDef::new(BlobPins::Refcount).big_integer().not_null())
                    .col(
                        ColumnDef::new(BlobPins::Purging)
                            .boolean()
                            .not_null()
                            .default(false),
                    )
                    .col(ColumnDef::new(BlobPins::CreatedAt).big_integer().not_null())
                    .to_owned(),
            )
            .await?;

        manager
            .create_index(
                Index::create()
                    .name(IDX_BLOB_PINS_STORAGE_VERSION)
                    .table(BlobPins::Table)
                    .col(BlobPins::StorageFileId)
                    .col(BlobPins::Version)
                    .unique()
                    .to_owned(),
            )
            .await?;

        // One ADD COLUMN per statement. SQLite rejects a multi-option ALTER.
        manager
            .alter_table(
                Table::alter()
                    .table(Files::Table)
                    .add_column(blob_pin_id_column(sqlite))
                    .to_owned(),
            )
            .await?;

        manager
            .create_index(
                Index::create()
                    .name(IDX_FILES_BLOB_PIN)
                    .table(Files::Table)
                    .col(Alias::new("blob_pin_id"))
                    .to_owned(),
            )
            .await?;

        manager
            .alter_table(
                Table::alter()
                    .table(FileVersions::Table)
                    .add_column(blob_pin_id_column(sqlite))
                    .to_owned(),
            )
            .await?;

        manager
            .create_index(
                Index::create()
                    .name(IDX_FILE_VERSIONS_BLOB_PIN)
                    .table(FileVersions::Table)
                    .col(Alias::new("blob_pin_id"))
                    .to_owned(),
            )
            .await?;

        // Postgres (and any backend that can add a constraint in ALTER).
        // SQLite already has the FK inline on the column.
        if !sqlite {
            manager
                .create_foreign_key(
                    ForeignKey::create()
                        .name(FK_FILES_BLOB_PIN)
                        .from(Files::Table, Alias::new("blob_pin_id"))
                        .to(BlobPins::Table, BlobPins::Id)
                        .on_delete(ForeignKeyAction::Restrict)
                        .on_update(ForeignKeyAction::NoAction)
                        .to_owned(),
                )
                .await?;

            manager
                .create_foreign_key(
                    ForeignKey::create()
                        .name(FK_FILE_VERSIONS_BLOB_PIN)
                        .from(FileVersions::Table, Alias::new("blob_pin_id"))
                        .to(BlobPins::Table, BlobPins::Id)
                        .on_delete(ForeignKeyAction::Restrict)
                        .on_update(ForeignKeyAction::NoAction)
                        .to_owned(),
                )
                .await?;
        }

        Ok(())
    }

    async fn down(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        // down() is only safe while no blob_pins row exists.
        // After S2 writes a pin, rollback is a forward fix, never down().
        // Dropping these columns makes an older binary purge_all a deleted
        // source and destroy bytes a fork still names. Do not run this to
        // clean up a database that has pins.

        let sqlite = manager.get_database_backend() == DatabaseBackend::Sqlite;

        if !sqlite {
            manager
                .drop_foreign_key(
                    ForeignKey::drop()
                        .name(FK_FILES_BLOB_PIN)
                        .table(Files::Table)
                        .to_owned(),
                )
                .await
                .ok();
            manager
                .drop_foreign_key(
                    ForeignKey::drop()
                        .name(FK_FILE_VERSIONS_BLOB_PIN)
                        .table(FileVersions::Table)
                        .to_owned(),
                )
                .await
                .ok();
        }

        manager
            .drop_index(
                Index::drop()
                    .name(IDX_FILES_BLOB_PIN)
                    .table(Files::Table)
                    .to_owned(),
            )
            .await?;
        manager
            .drop_index(
                Index::drop()
                    .name(IDX_FILE_VERSIONS_BLOB_PIN)
                    .table(FileVersions::Table)
                    .to_owned(),
            )
            .await?;

        manager
            .alter_table(
                Table::alter()
                    .table(Files::Table)
                    .drop_column(Alias::new("blob_pin_id"))
                    .to_owned(),
            )
            .await?;
        manager
            .alter_table(
                Table::alter()
                    .table(FileVersions::Table)
                    .drop_column(Alias::new("blob_pin_id"))
                    .to_owned(),
            )
            .await?;

        manager
            .drop_index(
                Index::drop()
                    .name(IDX_BLOB_PINS_STORAGE_VERSION)
                    .table(BlobPins::Table)
                    .to_owned(),
            )
            .await?;

        manager
            .drop_table(Table::drop().table(BlobPins::Table).to_owned())
            .await
    }
}

#[derive(Iden)]
pub(crate) enum BlobPins {
    Table,
    Id,
    StorageFileId,
    StorageCreatedAt,
    Version,
    Layout,
    Refcount,
    Purging,
    CreatedAt,
}
