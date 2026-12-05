//! Static SPA responses: a missing hashed chunk must not be cacheable, the
//! shell still answers dot-less paths, and the un-hashed worker entry
//! revalidates when the embed table contains it.
//!
//! CI runs this crate with and without `web/dist`. An empty embed still
//! 404s `/assets/*` and still serves the HTML shell for dot-less paths.
//! `/sw.js` is asserted either way.

use actix_web::{http::header, test};
use hoodik::server;

fn header_str(
    resp: &actix_web::dev::ServiceResponse<impl actix_web::body::MessageBody>,
    name: header::HeaderName,
) -> Option<String> {
    resp.headers()
        .get(name)
        .and_then(|value| value.to_str().ok())
        .map(str::to_owned)
}

#[actix_web::test]
async fn missing_asset_is_plain_text_and_not_stored() {
    let context = context::Context::mock_sqlite().await;
    let app = test::init_service(server::app(context)).await;

    let req = test::TestRequest::get()
        .uri("/assets/does-not-exist.js")
        .to_request();
    let resp = test::call_service(&app, req).await;

    assert_eq!(resp.status(), 404);
    assert_eq!(
        header_str(&resp, header::CACHE_CONTROL).as_deref(),
        Some("no-store")
    );
    assert_eq!(
        header_str(&resp, header::CONTENT_TYPE).as_deref(),
        Some("text/plain; charset=utf-8")
    );
    let body = test::read_body(resp).await;
    assert_eq!(body, "Not found");
}

#[actix_web::test]
async fn dotless_path_still_returns_the_html_shell() {
    let context = context::Context::mock_sqlite().await;
    let app = test::init_service(server::app(context)).await;

    let req = test::TestRequest::get().uri("/account").to_request();
    let resp = test::call_service(&app, req).await;

    assert_eq!(resp.status(), 200);
    assert_eq!(
        header_str(&resp, header::CACHE_CONTROL).as_deref(),
        Some("no-cache")
    );
    let content_type = header_str(&resp, header::CONTENT_TYPE).unwrap_or_default();
    assert!(
        content_type.starts_with("text/html"),
        "dot-less path content-type was {content_type}"
    );
}

#[actix_web::test]
async fn sw_js_revalidates_when_present_and_404s_cleanly_when_absent() {
    let context = context::Context::mock_sqlite().await;
    let app = test::init_service(server::app(context)).await;

    let req = test::TestRequest::get().uri("/sw.js").to_request();
    let resp = test::call_service(&app, req).await;
    let cache = header_str(&resp, header::CACHE_CONTROL);
    let content_type = header_str(&resp, header::CONTENT_TYPE).unwrap_or_default();

    if resp.status().is_success() {
        assert_eq!(cache.as_deref(), Some("no-cache"));
        assert!(
            content_type.starts_with("text/javascript"),
            "sw.js content-type was {content_type}"
        );
    } else {
        assert_eq!(resp.status(), 404);
        assert_eq!(cache.as_deref(), Some("no-store"));
        assert_eq!(content_type, "text/plain; charset=utf-8");
    }
}
