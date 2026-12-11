//! Every HTTP call carries the token, and the Host and Origin headers are checked (design
//! §11, "What `rehearsal up` does"; §15, "Another program calls the local server").
//!
//! - Host must name this server on loopback: `127.0.0.1:<port>` or `localhost:<port>`.
//!   A page that rebinds its own name to 127.0.0.1 sends its own name, and is refused.
//! - Origin, when a browser sends one, must be this server's own: a page elsewhere, or
//!   on another local port, is refused.
//! - The token from `server.json` must come with the call: in `Authorization: Bearer
//!   <token>`, as a program sends it; or, for the screens (package 2.4), in this server's
//!   cookie, which a browser sends with every page, fetch and event stream. A page opened
//!   once with `?token=<token>` gets the cookie: the GET is let through, and the screens'
//!   route sets the cookie and sends the browser on to the address without the token.
//!
//! The check runs before any route, a later package's included, and before the reply
//! for a path that does not exist.

use axum::extract::{Request, State};
use axum::http::{HeaderMap, Method, StatusCode, Uri, header};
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
    let token = &shared.info().token;
    let carries_token = header_is(headers, header::AUTHORIZATION, |value| {
        value
            .strip_prefix("Bearer ")
            .is_some_and(|given| token::same(given, token))
    }) || cookie(headers, port).is_some_and(|given| token::same(given, token))
        || (request.method() == Method::GET
            && query_token(request.uri()).is_some_and(|given| token::same(given, token)));
    if !carries_token {
        return refuse(
            StatusCode::UNAUTHORIZED,
            "the token from server.json is required",
        );
    }
    next.run(request).await
}

/// The name of this server's cookie. Cookies are kept per host, not per port, so two
/// servers on 127.0.0.1 each name their own.
pub(crate) fn cookie_name(port: u16) -> String {
    format!("rehearsal-{port}")
}

/// The token in this server's cookie, if a `Cookie` header carries it.
fn cookie(headers: &HeaderMap, port: u16) -> Option<&str> {
    let name = cookie_name(port);
    headers
        .get_all(header::COOKIE)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(';'))
        .find_map(|pair| {
            let (k, v) = pair.trim().split_once('=')?;
            (k == name).then_some(v)
        })
}

/// The `token` parameter of a query, if it has one.
pub(crate) fn query_token(uri: &Uri) -> Option<&str> {
    uri.query()?
        .split('&')
        .find_map(|pair| pair.strip_prefix("token="))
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
