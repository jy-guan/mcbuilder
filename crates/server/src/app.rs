//! The files of the web app, which are part of the program.

use axum::http::header::{CACHE_CONTROL, CONTENT_SECURITY_POLICY, CONTENT_TYPE};
use axum::http::{HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};

include!(concat!(env!("OUT_DIR"), "/app.rs"));

/// What `GET /` says if the app was not built.
const NOTE: &str = "mcbuilder is running. The web app is not built yet: run `npm ci` and \
                    `npm run build` in `web`, then build mcbuilder again. The API is \
                    described in docs/SERVER.md.\n";

/// The page may load only the app's own files, and no page may frame it.
const POLICY: &str = "default-src 'self'; style-src 'self' 'unsafe-inline'; \
                      img-src 'self' data:; object-src 'none'; base-uri 'none'; \
                      form-action 'none'; frame-ancestors 'none'";

/// The answer to `GET /`.
pub(crate) async fn root() -> Response {
    file("/index.html").unwrap_or_else(|| NOTE.into_response())
}

/// The file of the app at an address.
pub(crate) fn file(address: &str) -> Option<Response> {
    let &(_, kind, bytes) = FILES.iter().find(|(at, ..)| *at == address)?;
    // The names under `assets` change when their contents do.
    let cache = if address.starts_with("/assets/") {
        "public, max-age=31536000, immutable"
    } else {
        "no-cache"
    };
    let headers = [(CONTENT_TYPE, kind), (CACHE_CONTROL, cache)];
    let mut response = (StatusCode::OK, headers, bytes).into_response();
    if kind.starts_with("text/html") {
        let policy = HeaderValue::from_static(POLICY);
        response
            .headers_mut()
            .insert(CONTENT_SECURITY_POLICY, policy);
    }
    Some(response)
}
