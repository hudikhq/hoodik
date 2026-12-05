//! A name for object keys that already exist.
//!
//! `storage_file_id` is a path component, not a live `files.id`. The source
//! row may be gone while holders still point here. No row is written by
//! this release; the table exists so a later writer can pin bytes without
//! a second migration.

use sea_orm::entity::prelude::*;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, DeriveEntityModel, Eq)]
#[sea_orm(table_name = "blob_pins")]
pub struct Model {
    #[sea_orm(primary_key, auto_increment = false)]
    pub id: Uuid,
    /// Uuid already baked into the object name.
    pub storage_file_id: Uuid,
    /// Timestamp already baked into a legacy flat name.
    pub storage_created_at: i64,
    /// Version directory, or 1 when the bytes are a flat file.
    pub version: i32,
    /// `legacy` or `versioned`, frozen at insert.
    pub layout: String,
    pub refcount: i64,
    pub purging: bool,
    pub created_at: i64,
}

#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
pub enum Relation {
    #[sea_orm(has_many = "super::files::Entity")]
    Files,
    #[sea_orm(has_many = "super::file_versions::Entity")]
    FileVersions,
}

impl Related<super::files::Entity> for Entity {
    fn to() -> RelationDef {
        Relation::Files.def()
    }
}

impl Related<super::file_versions::Entity> for Entity {
    fn to() -> RelationDef {
        Relation::FileVersions.def()
    }
}

impl ActiveModelBehavior for ActiveModel {}
