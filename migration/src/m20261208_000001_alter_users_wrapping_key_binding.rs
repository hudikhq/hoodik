use sea_orm_migration::prelude::*;

use crate::m20220101_000001_create_users::Users;

/// Optional identity-signed wrapping-key declaration for the account.
/// Null means the account has not published one. Share routes do not read it.
#[derive(DeriveMigrationName)]
pub(crate) struct Migration;

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager
            .alter_table(
                Table::alter()
                    .table(Users::Table)
                    .add_column(
                        ColumnDef::new(Alias::new("wrapping_key_binding"))
                            .text()
                            .null(),
                    )
                    .to_owned(),
            )
            .await
    }

    async fn down(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager
            .alter_table(
                Table::alter()
                    .table(Users::Table)
                    .drop_column(Alias::new("wrapping_key_binding"))
                    .to_owned(),
            )
            .await
    }
}
