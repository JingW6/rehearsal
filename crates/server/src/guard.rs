//! Every HTTP call carries the token, and the Host and Origin headers are checked (design
//! §11, "What `rehearsal up` does"; §15, "Another program calls the local server").
//!
//! - Host must name this server on loopback: `127.0.0.1:<port>` or `localhost:<port>`.
//!   A page that rebinds its own name to 127.0.0.1 sends its own name, and is refused.
//! - Origin, when a browser sends one, must be this server's own: a page elsewhere, or
//!   on another local port, is refused.
//! - `Authorization: Bearer <token>` must carry the token from `server.json`.
//!
//! The check runs before any route, a later package's included, and before the reply
//! for a path that does not exist.

use axum::extract::{Request, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};

use crate::{Shared, token};

pub(crate) async fn check(State(shared): State<Shared>, request: Request, next: Next) -> Response {
    let port = shared.info().port;
    let headers = request.headers();
    if !header_is(headers, header::HOST, |host| local(host, port, "")) {
        return refuse(
            StatusCode::FORBIDDEN,
            "the Host header does not name this server",
        );
    }
    if headers.contains_key(header::ORIGIN)
        && !header_is(headers, header::ORIGIN, |origin| {
            local(origin, port, "http://")
        })
    {
        return refuse(
            StatusCode::FORBIDDEN,
            "requests from another origin are refused",
        );
    }
    let carries_token = header_is(headers, header::AUTHORIZATION, |value| {
        value
            .strip_prefix("Bearer ")
            .is_some_and(|given| token::same(given, &shared.info().token))
    });
    if !carries_token {
        return refuse(
            StatusCode::UNAUTHORIZED,
            "the token from server.json is required",
        );
    }
    next.run(request).await
}

fn header_is(headers: &HeaderMap, name: header::HeaderName, ok: impl Fn(&str) -> bool) -> bool {
    let mut values = headers.get_all(name).iter();
    match (values.next(), values.next()) {
        (Some(value), None) => value.to_str().is_ok_and(ok),
        _ => false,
    }
}

/// `value` is `<scheme>127.0.0.1:<port>` or `<scheme>localhost:<port>`.
fn local(value: &str, port: u16, scheme: &str) -> bool {
    let Some(rest) = value.strip_prefix(scheme) else {
        return false;
    };
    let Some((host, given)) = rest.rsplit_once(':') else {
        return false;
    };
    (host == "127.0.0.1" || host.eq_ignore_ascii_case("localhost"))
        && given.parse::<u16>().is_ok_and(|given| given == port)
}

fn refuse(status: StatusCode, why: &'static str) -> Response {
    (status, axum::Json(serde_json::json!({ "error": why }))).into_response()
}
