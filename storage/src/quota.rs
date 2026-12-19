//! Quota checks for writes that change the size of an existing file.
//!
//! Quotas are charged to the file's owner, on the `size` column of the files
//! they own (see [`crate::repository::query::Query::used_space`]). Replacing a
//! file's content swaps its size for the new declared size when the version
//! finalizes, so the check here charges only the growth, and charges it to the
//! owner no matter which user (owner, co-owner or editor) makes the edit.
//! Edits that keep the size the same or shrink it are always allowed, so an
//! owner who is already over quota can still trim a file.

use context::Context;
use entity::{user_files, users, ColumnTrait, ConnectionTrait, EntityTrait, QueryFilter, Uuid};
use error::{AppResult, Error};

use crate::repository::Repository;

/// Owner of the file, as recorded on its owner row.
async fn owner_of<T: ConnectionTrait>(connection: &T, file_id: Uuid) -> AppResult<users::Model> {
    let row = user_files::Entity::find()
        .filter(user_files::Column::FileId.eq(file_id))
        .filter(user_files::Column::IsOwner.eq(true))
        .one(connection)
        .await?
        .ok_or_else(|| Error::NotFound("file_not_found".to_string()))?;

    users::Entity::find_by_id(row.user_id)
        .one(connection)
        .await?
        .ok_or_else(|| Error::NotFound("user_not_found".to_string()))
}

/// Refuses growing the file from `current_size` to `next_size` bytes when the
/// growth would put the file's owner, or the instance, over its quota.
pub(crate) async fn check_owner_growth<T: ConnectionTrait>(
    connection: &T,
    context: &Context,
    file_id: Uuid,
    current_size: i64,
    next_size: i64,
) -> AppResult<()> {
    let growth = next_size.saturating_sub(current_size.max(0));
    if growth <= 0 {
        return Ok(());
    }

    let owner = owner_of(connection, file_id).await?;
    let repository = Repository::new(connection);

    let quota = match owner.quota {
        Some(v) => Some(v.max(0) as u64),
        None => context.settings.inner().await.users.quota_bytes(),
    };

    if let Some(quota) = quota {
        let used = repository.query(owner.id).used_space().await?;
        if used.saturating_add(growth) > quota as i64 {
            return Err(Error::BadRequest("quota_exceeded".to_string()));
        }
    }

    if let Some(instance_quota) = context.config.app.storage_instance_quota_bytes {
        let used = repository.instance_used_space().await?;
        if used.saturating_add(growth) > instance_quota as i64 {
            return Err(Error::BadRequest("quota_exceeded".to_string()));
        }
    }

    Ok(())
}
