//! Builds 2 and Done when 4: every HTTP call carries the token, and the Host and Origin
//! headers are checked. A request without the token, or with a foreign Origin, is
//! refused, on every route, including one a later package registers.

mod support;

use axum::Json;
use server::{Route, RouteModule};
use support::*;

fn later_package() -> RouteModule {
    RouteModule {
        name: "ingest",
        routes: vec![Route::post("/ingest", || async {
            Json(serde_json::json!({"stored": 0}))
        })],
    }
}

#[test]
fn a_request_without_the_token_or_with_a_foreign_origin_or_host_is_refused() {
    let root = folder("guard");
    let running = start_with(&root, vec![later_package()], vec![]);
    let file = running.info().clone();
    let port = file.port;
    let host = ("Host", format!("127.0.0.1:{port}"));
    let token = ("Authorization", format!("Bearer {}", file.token));

    for line in [
        "GET /health",
        "GET /status",
        "GET /events",
        "POST /ingest",
        "GET /nowhere",
    ] {
        let (code, body) = raw(port, line, std::slice::from_ref(&host));
        assert_eq!(code, 401, "{line} without the token: {body}");

        let wrong = ("Authorization", format!("Bearer {}", "0".repeat(64)));
        assert_eq!(
            raw(port, line, &[host.clone(), wrong]).0,
            401,
            "{line}, wrong token"
        );

        let foreign = ("Origin", "http://evil.example".to_owned());
        let (code, body) = raw(port, line, &[host.clone(), token.clone(), foreign]);
        assert_eq!(code, 403, "{line} from a foreign origin: {body}");

        let other_port = (
            "Origin",
            format!("http://127.0.0.1:{}", port.wrapping_add(1)),
        );
        assert_eq!(
            raw(port, line, &[host.clone(), token.clone(), other_port]).0,
            403,
            "{line} from another local port"
        );

        let rebinding = ("Host", format!("evil.example:{port}"));
        assert_eq!(
            raw(port, line, &[rebinding, token.clone()]).0,
            403,
            "{line} under a foreign Host"
        );
        assert_eq!(
            raw(port, line, std::slice::from_ref(&token)).0,
            403,
            "{line} with no Host"
        );
    }

    // The same requests, done right, get through.
    assert_eq!(
        raw(port, "GET /health", &[host.clone(), token.clone()]).0,
        200
    );
    assert_eq!(
        raw(port, "POST /ingest", &[host.clone(), token.clone()]).0,
        200
    );
    let own = ("Origin", format!("http://127.0.0.1:{port}"));
    assert_eq!(
        raw(port, "GET /status", &[host.clone(), token.clone(), own]).0,
        200
    );
    let named = ("Host", format!("localhost:{port}"));
    let named_origin = ("Origin", format!("http://localhost:{port}"));
    assert_eq!(
        raw(port, "GET /health", &[named, token.clone(), named_origin]).0,
        200
    );
    assert_eq!(raw(port, "GET /nowhere", &[host, token]).0, 404);

    running.stop();
}
