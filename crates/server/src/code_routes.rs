//! The routes `rehearsal pack allow` calls (package 6.2, sentences 6 and 13):
//!
//! - `POST /pack/review`: `{"pack": "<pack>"}`. The content hash of the pack as it is
//!   installed now, and each of its components: kind, hash, size and what it imports, or
//!   why it may not run.
//! - `POST /pack/allow`: `{"pack": "<pack>", "hash": "<the hash you were shown>"}`. Allows
//!   the code of that one hash. Refused if the pack was re-pinned since it was shown, or
//!   if a component asks for a file, the network, a clock or anything else the kernel
//!   does not hand it.

use axum::Json;
use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use serde::Deserialize;
use serde_json::json;
use wasm_host::Refusal;

use crate::{Route, RouteModule, Shared};

pub fn routes() -> RouteModule {
    RouteModule {
        name: "code",
        routes: vec![
            Route::post("/pack/review", review),
            Route::post("/pack/allow", allow),
        ],
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Review {
    pack: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Allow {
    pack: String,
    hash: String,
}

fn refused(e: Refusal) -> Response {
    let status = match e {
        Refusal::Missing(_) => StatusCode::NOT_FOUND,
        _ => StatusCode::BAD_REQUEST,
    };
    (status, Json(json!({ "error": e.to_string() }))).into_response()
}

async fn blocking(
    shared: Shared,
    work: impl FnOnce(&Shared) -> Response + Send + 'static,
) -> Response {
    match tokio::task::spawn_blocking(move || work(&shared)).await {
        Ok(r) => r,
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "error": e.to_string() })),
        )
            .into_response(),
    }
}

/// `POST /pack/review`.
async fn review(State(shared): State<Shared>, Json(Review { pack }): Json<Review>) -> Response {
    blocking(shared, move |s| match wasm_host::review(s.db(), &pack) {
        Ok(review) => Json(review).into_response(),
        Err(e) => refused(e),
    })
    .await
}

/// `POST /pack/allow`.
async fn allow(State(shared): State<Shared>, Json(Allow { pack, hash }): Json<Allow>) -> Response {
    blocking(shared, move |s| {
        match wasm_host::allow(s.db(), &pack, &hash, s.now()) {
            Ok(allowed) => {
                s.events().publish("intake", json!({}));
                Json(allowed).into_response()
            }
            Err(e) => refused(e),
        }
    })
    .await
}
