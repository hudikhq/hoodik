use sea_orm_migration::prelude::*;

use crate::m20230521_074334_create_links::Links;

/// Cipher that encrypted a public link's metadata (`encrypted_name`,
/// `encrypted_file_key`, `encrypted_thumbnail`).
///
/// NULL means a link written before this column existed: Ascon-128a under
/// the link key. No default and no backfill — existing rows stay NULL and
/// the table is not rewritten.
#[derive(DeriveMigrationName)]
pub(crate) struct Migration;

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        // One ADD COLUMN per statement. SQLite rejects a multi-action ALTER;
        // Postgres accepts either shape.
        manager.alter_table(add_cipher()).await
    }

    async fn down(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        // Same single-action ALTER on both backends. SQLite drops the column
        // in place (3.35+); there is no index or foreign key on it to rebuild.
        manager.alter_table(drop_cipher()).await
    }
}

pub(crate) fn add_cipher() -> TableAlterStatement {
    Table::alter()
        .table(Links::Table)
        .add_column(ColumnDef::new(Alias::new("cipher")).string_len(32).null())
        .to_owned()
}

pub(crate) fn drop_cipher() -> TableAlterStatement {
    Table::alter()
        .table(Links::Table)
        .drop_column(Alias::new("cipher"))
        .to_owned()
}
