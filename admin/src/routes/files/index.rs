use actix_web::{route, web, HttpResponse};
use auth::data::staff::Staff;
use context::Context;
use error::AppResult;

use crate::{data::files::response::Response, repository::Repository};

/// Totals for non-folder files on the platform, plus available space.
/// `stats` is at most one aggregate row.
///
/// Response: [crate::data::files::response::Response]
#[route("/api/admin/files", method = "GET")]
pub(crate) async fn index(staff: Staff, context: web::Data<Context>) -> AppResult<HttpResponse> {
    staff.is_admin_or_err()?;

    let context = context.into_inner();
    let repository = Repository::new(&context, &context.db);

    let stats = repository.files().stats().await?;
    let (total_size, total_files) = crate::data::files::stats::totals(&stats);
    let available_space = repository.files().available_space(total_size).await?;

    Ok(HttpResponse::Ok().json(Response {
        available_space,
        stats,
        total_size,
        total_files,
    }))
}
