//! Keeping web pages that the user visits away from the server.

use std::sync::Arc;

use axum::body::HttpBody;
use axum::extract::{Request, State};
use axum::http::header::{CACHE_CONTROL, CONTENT_TYPE, HOST, ORIGIN, X_CONTENT_TYPE_OPTIONS};
use axum::http::{HeaderValue, StatusCode};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};

use crate::App;
use crate::api::Refused;

/// Refuses requests that are not the app's own. Answers are kept out of caches
/// unless they say otherwise, and browsers are told not to guess their types.
pub(crate) async fn guard(State(app): State<Arc<App>>, request: Request, next: Next) -> Response {
    let mut response = match check(app.port, &request) {
        Ok(()) => next.run(request).await,
        Err(refused) => refused.into_response(),
    };
    let headers = response.headers_mut();
    let no_store = HeaderValue::from_static("no-store");
    headers.entry(CACHE_CONTROL).or_insert(no_store);
    let as_sent = HeaderValue::from_static("nosniff");
    headers.insert(X_CONTENT_TYPE_OPTIONS, as_sent);
    response
}

fn check(port: u16, request: &Request) -> Result<(), Refused> {
    let headers = request.headers();
    let forbidden = |message: &str| Refused::new(StatusCode::FORBIDDEN, message);

    let mut hosts = headers.get_all(HOST).iter();
    let host = match (hosts.next(), hosts.next()) {
        (Some(host), None) => host.to_str().ok(),
        _ => None,
    };
    let host = host
        .filter(|host| is_local(host, port))
        .ok_or_else(|| forbidden("the Host must be 127.0.0.1 or localhost, with the port"))?;

    let own = format!("http://{host}");
    if headers.get_all(ORIGIN).iter().any(|origin| origin != &own) {
        return Err(forbidden("requests from other origins are refused"));
    }

    if !request.body().is_end_stream() {
        let kind = headers.get(CONTENT_TYPE).and_then(|v| v.to_str().ok());
        let kind = kind.and_then(|v| v.split(';').next());
        if !kind.is_some_and(|v| v.trim().eq_ignore_ascii_case("application/json")) {
            let message = "the body must have the type application/json";
            return Err(Refused::new(StatusCode::UNSUPPORTED_MEDIA_TYPE, message));
        }
    }
    Ok(())
}

fn is_local(host: &str, port: u16) -> bool {
    let (name, given) = match host.rsplit_once(':') {
        Some((name, given)) => (name, given == port.to_string()),
        // Browsers leave out the usual port.
        None => (host, port == 80),
    };
    given && (name == "127.0.0.1" || name.eq_ignore_ascii_case("localhost"))
}
