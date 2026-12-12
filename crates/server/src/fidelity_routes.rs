//! The fidelity gate over the server's API (package 3.5, Builds 3 and 5). The Fidelity
//! panel on the Entity card is package 3.4; here the gate is asked through:
//!
//! - `GET /fidelity`: the activation in effect, and each person the job counted, those
//!   tested first by rank: the verdict under the set-up in effect with its numbers, why a
//!   test waits and the next date it may run, and every earlier result.
//! - `GET /fidelity/{person}`: the gate on one person, decided by learn's one function
//!   with the set-up the wire has in effect. A change of set-up takes effect here and
//!   closes every gate at once.
//!
//! Nothing here samples a prediction: a caller that would show one asks this gate first,
//! and again before it returns what it sampled.

use axum::Json;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use kernel::nouns::EntityId;
use learn::fidelity::job::Wire;
use learn::fidelity::{Activation, Fidelity, Gate, Status};
use serde::Serialize;

use crate::{Route, RouteModule, Shared};

pub fn routes<W: Wire + 'static>() -> RouteModule {
    RouteModule {
        name: "fidelity",
        routes: vec![
            Route::get("/fidelity", list::<W>),
            Route::get("/fidelity/{person}", gate::<W>),
        ],
    }
}

fn refused(status: StatusCode, why: impl Into<String>) -> Response {
    (status, Json(serde_json::json!({ "error": why.into() }))).into_response()
}

fn failed(e: impl std::fmt::Display) -> Response {
    refused(StatusCode::INTERNAL_SERVER_ERROR, format!("fidelity: {e}"))
}

async fn blocking(
    shared: Shared,
    work: impl FnOnce(&Shared) -> Result<Response, Response> + Send + 'static,
) -> Response {
    match tokio::task::spawn_blocking(move || work(&shared)).await {
        Ok(Ok(r) | Err(r)) => r,
        Err(e) => failed(e),
    }
}

/// The set-up the wire has in effect, observed before anything is read, so a change
/// closes the gates before they are shown.
fn observed<'a, W: Wire>(shared: &'a Shared) -> Result<Fidelity<'a>, Response> {
    let db = shared.db();
    let f = Fidelity::open(db).map_err(failed)?;
    if let Some(setup) = W::inputs(db).and_then(|i| i.setup()) {
        f.observe(&setup, shared.now()).map_err(failed)?;
    }
    Ok(f)
}

#[derive(Serialize)]
struct Listed {
    activation: Option<Activation>,
    people: Vec<Status>,
}

/// `GET /fidelity`.
async fn list<W: Wire + 'static>(State(shared): State<Shared>) -> Response {
    blocking(shared, |shared| {
        let f = observed::<W>(shared)?;
        Ok(Json(Listed {
            activation: f.current().map_err(failed)?,
            people: f.people().map_err(failed)?,
        })
        .into_response())
    })
    .await
}

/// The gate as a screen, a command or a tool reads it.
#[derive(Serialize)]
struct Shown {
    #[serde(flatten)]
    gate: Gate,
    why: String,
}

/// `GET /fidelity/{person}`.
async fn gate<W: Wire + 'static>(
    State(shared): State<Shared>,
    Path(person): Path<String>,
) -> Response {
    blocking(shared, move |shared| {
        let f = observed::<W>(shared)?;
        let gate = f
            .decide(&EntityId::new(person), None, shared.now())
            .map_err(failed)?;
        let why = gate.why();
        Ok(Json(Shown { gate, why }).into_response())
    })
    .await
}
