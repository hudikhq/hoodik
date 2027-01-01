//! Route for replacing the content of an editable file.
//!
//! Under the versioned-chunks model this is a two-phase operation: this
//! call only allocates a fresh `pending_version` and stores the in-flight
//! upload metadata (size, chunks). The actual chunk uploads land via
//! `POST /api/storage/{file_id}` and the auto-finalize fires once the
//! last chunk arrives. The active version's chunks are NEVER touched
//! here — readers continue to see the previous content uninterrupted.
//!
//! Returns 409 `another_edit_is_in_progress` when a pending edit already
//! exists; the client can retry with `force = true` to abandon the prior
//! pending and start fresh. On force-recovery, the orphaned pending
//! directory is purged from disk after the DB commit.

use actix_web::{route, web, HttpRequest, HttpResponse};
use auth::data::claims::Claims;
use context::Context;
use entity::{TransactionTrait, Uuid};
use error::AppResult;
use fs::prelude::*;

use crate::{
    data::replace_content::ReplaceContent,
    repository::{cached::evict_file, Repository},
};

/// Request: [crate::data::replace_content::ReplaceContent]
///
/// Response: [crate::data::app_file::AppFile]
#[route("/api/storage/{file_id}/content", method = "PUT")]
pub(crate) async fn replace_content(
    req: HttpRequest,
    claims: Claims,
    context: web::Data<Context>,
    data: web::Json<ReplaceContent>,
) -> AppResult<HttpResponse> {
    let context = context.into_inner();
    let file_id: Uuid = util::actix::path_var(&req, "file_id")?;
    crate::permission::require_write(&context.db, file_id, claims.sub).await?;
    let validated = data.into_inner().validate_into(file_id)?;

    let fs = Fs::new(&context.config);

    // Allocating the pending version and rewriting the search index are one
    // state change: a failure between them leaves the file pointing at a
    // version whose index describes the previous content. The transaction
    // went out incidentally when the force-recovery purge was added — the
    // comment below still assumes it, since the purge is only safe once the
    // DB has actually committed.
    let connection = context.db.begin().await?;

    // Serialize with the other quota reservations until this pending size is
    // recorded, so two replacements staged at once cannot both claim the
    // same free space.
    let _quota_guard = context::instance_quota_lock().lock().await;

    // The new content is charged to the file's owner, whoever saves it. Only
    // the growth over the current size counts, since the new version takes
    // the place of the current one once it finalizes.
    let current = Repository::new(&connection)
        .query(claims.sub)
        .get(file_id)
        .await?;
    crate::quota::check_owner_growth(
        &connection,
        &context,
        file_id,
        current.size.unwrap_or(0),
        validated.size,
    )
    .await?;

    let (file, abandoned_pending) = Repository::new(&connection)
        .manage(claims.sub)
        .replace_content(file_id, validated)
        .await?;

    connection.commit().await?;

    // Force-recovery side effect — drop the orphaned pending dir from
    // disk now that the DB has committed the new pending version. Best
    // effort: a failure here leaves disk garbage that next purge_all will
    // sweep up, but the user's edit flow is unaffected.
    if let Some(old_pending) = abandoned_pending {
        if let Err(e) = fs.purge_version(&file, old_pending).await {
            log::warn!(
                "Failed to purge abandoned pending v{} for file {}: {}. \
                 Disk garbage left behind; cleaned up on next file delete.",
                old_pending,
                file_id,
                e
            );
        }
    }

    // Cached metadata becomes stale once pending_version flips — evict
    // so the next read sees the new state.
    evict_file(file_id).await;

    Ok(HttpResponse::Ok().json(file))
}
