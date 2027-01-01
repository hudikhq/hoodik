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

/// Bytes the owner of `file_id` is charged, and the instance, counting the
/// active sizes plus the growth reserved by staged replacements of other
/// files. The file's own pending growth is left out because the caller
/// charges it through `growth`.
async fn charged_bytes<T: ConnectionTrait>(
    connection: &T,
    file_id: Uuid,
) -> AppResult<(users::Model, i64, i64)> {
    let owner = owner_of(connection, file_id).await?;
    let repository = Repository::new(connection);
    let user_used = repository
        .query(owner.id)
        .used_space_with_pending(Some(file_id))
        .await?;
    let instance_used = repository
        .instance_used_space_with_pending(Some(file_id))
        .await?;
    Ok((owner, user_used, instance_used))
}

async fn owner_quota(context: &Context, owner: &users::Model) -> Option<u64> {
    match owner.quota {
        Some(v) => Some(v.max(0) as u64),
        None => context.settings.inner().await.users.quota_bytes(),
    }
}

fn refuse_if_over(used: i64, growth: i64, quota: u64) -> AppResult<()> {
    if used.saturating_add(growth) > quota as i64 {
        return Err(Error::BadRequest("quota_exceeded".to_string()));
    }
    Ok(())
}

/// Refuses growing the file from `current_size` to `next_size` bytes when the
/// growth would put the file's owner, or the instance, over its quota.
///
/// Staged replacements of the owner's other files count toward the usage, so
/// several replacements staged before any of them finalizes cannot each be
/// admitted against the same free space.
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

    let (owner, user_used, instance_used) = charged_bytes(connection, file_id).await?;

    if let Some(quota) = owner_quota(context, &owner).await {
        refuse_if_over(user_used, growth, quota)?;
    }

    if let Some(instance_quota) = context.config.app.storage_instance_quota_bytes {
        refuse_if_over(instance_used, growth, instance_quota)?;
    }

    Ok(())
}

/// Refuses committing the staged replacement of `file` when its pending size
/// would put the owner, or the instance, over quota. A no-op when no
/// replacement is staged (a first upload was charged at create time).
pub(crate) async fn check_pending_commit<T: ConnectionTrait>(
    connection: &T,
    context: &Context,
    file: &crate::data::app_file::AppFile,
) -> AppResult<()> {
    if file.pending_version.is_none() {
        return Ok(());
    }
    let Some(pending_size) = file.pending_size else {
        return Ok(());
    };
    check_owner_commit(
        connection,
        context,
        file.id,
        file.size.unwrap_or(0),
        pending_size,
    )
    .await
}

/// Refuses committing a staged replacement whose new size would put the
/// file's owner, or the instance, over its quota. Replacements staged after
/// this check was added already reserved their growth, but one staged before
/// it, or admitted while a quota was higher, is caught here. Shrinking or
/// same-size edits are always allowed.
///
/// Only committed sizes count here, not the growth other staged replacements
/// reserved: those are checked again when they commit, so counting them now
/// would refuse a replacement that fits.
pub(crate) async fn check_owner_commit<T: ConnectionTrait>(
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

    if let Some(quota) = owner_quota(context, &owner).await {
        let used = repository.query(owner.id).used_space().await?;
        refuse_if_over(used, growth, quota)?;
    }

    if let Some(instance_quota) = context.config.app.storage_instance_quota_bytes {
        let used = repository.instance_used_space().await?;
        refuse_if_over(used, growth, instance_quota)?;
    }

    Ok(())
}
