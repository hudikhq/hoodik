//! # Client code module
//!
//! Through this module we are serving all the built client static files.
use crate::client::{_CLIENT, _DEFAULT};
use actix_web::{get, web, HttpRequest, HttpResponse, Responder};
use context::Context;

/// Build output under `assets/` is content-hashed, so a URL's body can never
/// change. Cache it for a year. Icons and the manifest get a modest window.
const CACHE_HASHED: &str = "public, max-age=31536000, immutable";
const CACHE_STATIC: &str = "public, max-age=3600";

/// The HTML shell must never be cached as immutable: it is the one file
/// whose content changes on deploy while its URL stays the same, and a
/// cached stale shell references hashed chunks that no longer exist.
///
/// The same value is used for un-hashed script entries (`sw.js`). `no-cache`
/// still allows storage, but the browser must revalidate before using it.
const CACHE_SHELL: &str = "no-cache";

/// A missing hashed chunk has to stay a miss. Without this, Cloudflare's
/// default 4h browser TTL pins the empty 404 and the tab keeps failing
/// after the file exists again.
const CACHE_MISSING: &str = "no-store";

const MISSING_BODY: &str = "Not found";

fn cache_control(filename: &str) -> &'static str {
    if filename.ends_with(".html") {
        CACHE_SHELL
    } else if filename.starts_with("assets/") {
        CACHE_HASHED
    } else if revalidates(filename) {
        CACHE_SHELL
    } else {
        CACHE_STATIC
    }
}

/// Stable-URL scripts import content-hashed chunks. `sw.js` is the upload
/// and download worker entry (`assets/transfer-*.js` and friends). A copy
/// cached across a deploy asks for files the new binary no longer has, and
/// the worker never starts. Hashed files live under `assets/` and are
/// handled above.
fn revalidates(filename: &str) -> bool {
    matches!(extension(filename), "js" | "mjs" | "wasm")
}

fn extension(filename: &str) -> &str {
    filename.rsplit('.').next().unwrap_or("")
}

fn not_found() -> HttpResponse {
    HttpResponse::NotFound()
        .insert_header(("Cache-Control", CACHE_MISSING))
        .content_type("text/plain; charset=utf-8")
        .body(MISSING_BODY)
}

/// Get content type from a filename
fn content_type(filename: &str) -> &str {
    match filename.split('.').next_back().unwrap_or("") {
        "html" => "text/html; charset=utf-8",
        "css" => "text/css",
        "js" => "text/javascript",
        "json" => "application/json",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "svg" => "image/svg+xml",
        "woff2" => "font/woff2",
        // The correct type is required for WebAssembly.instantiateStreaming —
        // browsers refuse to stream-compile application/octet-stream.
        "wasm" => "application/wasm",
        _ => "application/octet-stream",
    }
}

/// Catch all requests that don't match any internal routes and forward them to the frontend
#[get("/{filename:.*}")]
pub(crate) async fn client(
    _context: web::Data<Context>,
    _req: HttpRequest,
    info: web::Path<String>,
) -> impl Responder {
    let filename = info.into_inner();

    for (path, contents) in _CLIENT {
        if path == filename {
            let content_type = content_type(&filename);

            log::debug!("Client: {} -> {}", filename, content_type);

            return HttpResponse::Ok()
                .insert_header(("Cache-Control", cache_control(&filename)))
                .content_type(content_type)
                .body(contents);
        }
    }

    let path: Vec<&str> = filename.split('.').collect();

    if path.len() == 1 && !filename.starts_with("/api/") {
        return HttpResponse::Ok()
            .insert_header(("Cache-Control", CACHE_SHELL))
            .content_type("text/html; charset=utf-8")
            .body(_DEFAULT);
    }

    log::warn!("Client: Not found: {}", filename);

    not_found()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hashed_assets_stay_immutable() {
        assert_eq!(cache_control("assets/IndexView-CTf8cNx4.js"), CACHE_HASHED);
        assert_eq!(
            cache_control("assets/transfer_bg-B27HRmt2.wasm"),
            CACHE_HASHED
        );
    }

    #[test]
    fn html_shell_is_revalidated() {
        assert_eq!(cache_control("index.html"), CACHE_SHELL);
    }

    #[test]
    fn unhashed_script_entries_are_revalidated() {
        assert_eq!(cache_control("sw.js"), CACHE_SHELL);
        assert_eq!(cache_control("worker.mjs"), CACHE_SHELL);
        assert_eq!(cache_control("transfer_bg.wasm"), CACHE_SHELL);
    }

    #[test]
    fn icons_and_manifest_keep_a_modest_cache() {
        assert_eq!(cache_control("favicon-32x32.png"), CACHE_STATIC);
        assert_eq!(cache_control("manifest.json"), CACHE_STATIC);
        assert_eq!(cache_control("fonts/inter.css"), CACHE_STATIC);
    }

    #[test]
    fn missing_file_response_is_plain_and_not_stored() {
        let response = not_found();
        assert_eq!(response.status(), actix_web::http::StatusCode::NOT_FOUND);
        assert_eq!(
            response
                .headers()
                .get("cache-control")
                .and_then(|value| value.to_str().ok()),
            Some(CACHE_MISSING)
        );
        assert_eq!(
            response
                .headers()
                .get("content-type")
                .and_then(|value| value.to_str().ok()),
            Some("text/plain; charset=utf-8")
        );
    }
}
