use actix_web::{route, web, HttpResponse};
use auth::data::claims::Claims;
use context::Context;
use error::AppResult;

use crate::{data::stats::Response, repository::Repository};

/// Totals for the caller's files and storage quota.
///
/// `stats` is at most one aggregate row of non-folder files.
/// `used_space` still counts every owned row, folders included.
///
/// Response: [crate::data::stats::Response]
#[route("/api/storage/stats", method = "POST")]
pub(crate) async fn stats(claims: Claims, context: web::Data<Context>) -> AppResult<HttpResponse> {
    let context = context.into_inner();
    let repository = Repository::new(&context.db);
    let usage = repository.query(claims.sub).stats().await?;
    let (stats, total_size, total_files) =
        crate::data::stats::response_stats(usage.total_size, usage.total_files);

    Ok(HttpResponse::Ok().json(Response {
        stats,
        total_size,
        total_files,
        used_space: usage.used_space,
        quota: claims.get_quota(&context).await,
    }))
}
