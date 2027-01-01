use std::str::FromStr;

use actix_web::{route, web, HttpRequest, HttpResponse};
use auth::data::transfer_claims::StorageClaims;
use context::Context;
use entity::Uuid;
use error::{AppResult, Error};
use fs::{prelude::*, MAX_CHUNK_PAYLOAD_BYTES};
use futures::StreamExt;

use crate::{
    data::{app_file::AppFile, meta::Meta},
    permission::require_write,
    repository::{
        cached::{evict_file, get_file},
        Repository,
    },
};

/// Upload one chunk (per-chunk mode, legacy) or a tar archive of many
/// chunks (`?format=tar`, bulk mode).
///
/// Per-chunk request:
///   * Query: [`Meta`] (chunk index, optional checksum).
///   * Body: raw ciphertext for the chunk.
///
/// Bulk tar request (see [`super::upload_tar`]):
///   * Query: `format=tar`.
///   * Body: ustar archive whose entries are named `{chunk_index:06}.enc`.
///
/// Response: [`AppFile`] with updated chunk counters and, once the final
/// chunk has landed, the swapped-in active version and `finished_upload_at`
/// stamp.
#[route("/api/storage/{file_id}", method = "POST")]
pub(crate) async fn upload(
    req: HttpRequest,
    claims: StorageClaims,
    context: web::Data<Context>,
    body: web::Payload,
) -> AppResult<HttpResponse> {
    if util::actix::query_var::<String>(&req, "format").ok().as_deref() == Some("tar") {
        super::reject_tar_when_disabled(&context)?;
        return super::upload_tar::upload_tar(req, claims, context, body).await;
    }

    let meta = match web::Query::<Meta>::from_query(req.query_string()) {
        Ok(q) => q.into_inner(),
        Err(e) => return Err(Error::BadRequest(format!("invalid_query: {e}"))),
    };

    let request_body = collect_chunk_body(body).await?;
    upload_one_chunk(req, claims, context, meta, request_body).await
}

/// Classic single-chunk upload path, factored out so `upload` can stay a
/// thin dispatcher. Behaviour is identical to the pre-tar implementation:
/// checksum-verify, reject duplicates, push via the appropriate versioned
/// API, then auto-finalize if the write completed the file.
async fn upload_one_chunk(
    req: HttpRequest,
    claims: StorageClaims,
    context: web::Data<Context>,
    meta: Meta,
    request_body: web::Bytes,
) -> AppResult<HttpResponse> {
    if request_body.is_empty() {
        return Err(Error::BadRequest("no_file_data_received".to_string()));
    }

    let context = context.into_inner();
    let file_id: String = util::actix::path_var(&req, "file_id")?;
    let file_id = Uuid::from_str(&file_id)?;
    claims.validate_transfer_path(file_id, "upload")?;
    let (chunk, checksum, checksum_function) = meta.into_tuple()?;

    validate_checksum(checksum, checksum_function, &request_body)?;

    // Permission gate before any FS I/O: Readers / non-members get
    // rejected here so we don't waste bytes on chunk payload they have
    // no right to push.
    require_write(&context.db, file_id, claims.sub()).await?;

    let storage = Fs::new(&context.config);

    let mut file = get_file(&context, claims.sub(), file_id)
        .await
        .ok_or_else(|| Error::NotFound("file_not_found".to_string()))?;

    validate_chunk_size(&file, chunk, request_body.len())?;

    let versioned = file.use_versioned_layout();

    // Target version only matters on the versioned path. Non-editable
    // files never snapshot/swap; their chunks live directly in the
    // legacy flat layout and finalize only stamps `finished_upload_at`.
    let target_chunks = file
        .target_chunks()
        .ok_or(Error::BadRequest("file_has_no_chunks".to_string()))?;

    super::upload_tar::validate_chunk_index(chunk, target_chunks)?;

    let chunk_exists = if versioned {
        storage.exists_v(&file, file.target_version(), chunk).await?
    } else {
        storage.exists(&file, chunk).await?
    };
    if chunk_exists {
        return Err(Error::as_validation("chunk", "chunk_already_exists"));
    }

    // The quota was charged on the declared size: refuse the bytes that would
    // take this chunk, or the version, past what that size allows, before
    // writing them (see `crate::allowance`).
    let stored = if versioned {
        storage
            .stored_chunk_bytes_v(&file, file.target_version())
            .await?
    } else {
        storage.stored_chunk_bytes(&file).await?
    };
    crate::allowance::check_chunk(&file, &stored, chunk, request_body.len() as u64)?;

    if versioned {
        storage
            .push_v(&file, file.target_version(), chunk, &request_body)
            .await?;
    } else {
        storage.push(&file, chunk, &request_body).await?;
    }

    if file.is_file() {
        let stored = if versioned {
            storage
                .stored_chunk_bytes_v(&file, file.target_version())
                .await?
        } else {
            storage.stored_chunk_bytes(&file).await?
        };

        // Requests running in parallel each checked their chunk against what
        // was stored before them. Checked again now that this chunk is in:
        // a request that finds the version over its allowance takes its own
        // chunk back out, so whatever stays stored is within the allowance.
        let total: u64 = stored.iter().map(|(_, bytes)| *bytes).sum();
        if let Err(e) = crate::allowance::check_total(&file, total) {
            if versioned {
                storage
                    .remove_chunk_v(&file, file.target_version(), chunk)
                    .await?;
            } else {
                storage.remove_chunk(&file, chunk).await?;
            }
            return Err(e);
        }

        let stored: Vec<i64> = stored.into_iter().map(|(index, _)| index).collect();
        file.chunks_stored = Some(stored.len() as i64);
        file.uploaded_chunks = Some(stored);
    }

    if file.chunks_stored == Some(target_chunks) {
        // On the versioned (edit) path, snapshot insert + pointer swap +
        // prune commit together so a crash mid-finalize can't leave history
        // pointing at a version that doesn't exist. On the non-versioned
        // path `finish` only stamps `finished_upload_at` — the transaction
        // is redundant there, but keeping it uniform avoids a branch.
        use entity::TransactionTrait;
        let txn = context.db.begin().await?;
        // A staged replacement commits its pending size here. Re-check the
        // quota under the reservation lock; when it no longer fits, take this
        // last chunk back out so the client can retry once space is freed.
        let _quota_guard = context::instance_quota_lock().lock().await;
        if let Err(e) = crate::quota::check_pending_commit(&txn, context.as_ref(), &file).await {
            drop(txn);
            if versioned {
                storage
                    .remove_chunk_v(&file, file.target_version(), chunk)
                    .await?;
            } else {
                storage.remove_chunk(&file, chunk).await?;
            }
            evict_file(file_id).await;
            return Err(e);
        }
        let (mut finished_file, pruned) = Repository::new(&txn)
            .manage(claims.sub())
            .finish(&file, context.config.app.max_file_versions)
            .await?;
        txn.commit().await?;

        // Stale cache would point any immediate follow-up read at the
        // pre-swap version.
        evict_file(file_id).await;

        for version in pruned {
            if let Err(e) = storage.purge_version(&finished_file, version).await {
                log::warn!(
                    "Failed to purge pruned v{} for file {}: {}. \
                     On-disk garbage; caught by next purge_all on file delete.",
                    version,
                    file_id,
                    e
                );
            }
        }

        finished_file.chunks_stored = file.chunks_stored;
        finished_file.uploaded_chunks = file.uploaded_chunks;
        file = finished_file;
    }

    Ok(HttpResponse::Ok().json(file))
}

/// Read the raw payload stream into memory, bounded to a single chunk's
/// worth of bytes. The global `PayloadConfig` used to cap this via the
/// `web::Bytes` extractor; with `web::Payload` the cap lives here so the
/// ceiling stays the same as before the tar-upload dispatch landed.
async fn collect_chunk_body(mut body: web::Payload) -> AppResult<web::Bytes> {
    let mut buf = web::BytesMut::new();
    while let Some(chunk) = body.next().await {
        let chunk = chunk.map_err(|e| Error::BadRequest(format!("payload_read_failed: {e}")))?;
        if (buf.len() + chunk.len()) as u64 > MAX_CHUNK_PAYLOAD_BYTES {
            return Err(Error::as_validation(
                "chunk",
                "chunk_size_exceeds_max",
            ));
        }
        buf.extend_from_slice(&chunk);
    }
    Ok(buf.freeze())
}

fn validate_checksum(
    checksum: Option<String>,
    checksum_function: Option<String>,
    data: &[u8],
) -> AppResult<()> {
    let body_checksum = match checksum_function.as_deref() {
        Some("crc16") => Some(cryptfns::crc::crc16_digest(data)),
        Some("sha256") => Some(cryptfns::sha256::digest(data)),
        _ => None,
    };

    if let Some(body_checksum) = body_checksum.as_deref() {
        if checksum.as_deref() != Some(body_checksum) {
            let error = format!(
                "checksum_mismatch: '{}' != '{}'",
                checksum.unwrap_or_default(),
                body_checksum
            );

            return Err(Error::as_validation("checksum", &error));
        }
    } else {
        log::warn!("Not validating uploaded chunk checksum");
    }

    Ok(())
}

/// Reject bodies visibly larger than one chunk. The 1% tolerance matches
/// the historical behaviour of the route — a bit of slack for AEAD tags
/// and any future padding/header the cipher layer might add.
fn validate_chunk_size(_file: &AppFile, _chunk: i64, data_len: usize) -> AppResult<()> {
    if data_len as u64 > MAX_CHUNK_PAYLOAD_BYTES {
        let error = format!(
            "chunk_size_mismatch: expected max {MAX_CHUNK_PAYLOAD_BYTES}, but received {data_len}"
        );
        return Err(Error::as_validation("chunk", &error));
    }
    Ok(())
}
