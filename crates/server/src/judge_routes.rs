//! The judge's spot checks over the server's API (package 3.3, Build 5). The Ledger
//! screen's row for them is package 4.5; here a check is put and answered through:
//!
//! - `GET /judge/checks`: the checks put to you and not yet answered, oldest first, each
//!   with the reply's text, the message it answers when held, and what each outcome of
//!   its rubric version means; and every rubric version's agreement with you.
//! - `POST /judge/checks/{id}`: `{"said": "<outcome>"}`, the outcome you read in the
//!   reply. A check is answered once. Returns the check and its rubric version's
//!   agreement, which says whether it has stopped settling.

use axum::Json;
use axum::extract::{Path, Request, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use judge::JudgeError;
use judge::checks::{self, Agreement, Check, Held};
use kernel::nouns::EventId;
use memory::Memory;
use serde::{Deserialize, Serialize};
use store::Db;

use crate::{Route, RouteModule, Shared};

/// The largest body the answer route reads.
const BODY_LIMIT: usize = 4 << 10;

pub fn routes() -> RouteModule {
    RouteModule {
        name: "judge",
        routes: vec![
            Route::get("/judge/checks", list),
            Route::post("/judge/checks/{id}", answer),
        ],
    }
}

fn refused(status: StatusCode, why: impl Into<String>) -> Response {
    (status, Json(serde_json::json!({ "error": why.into() }))).into_response()
}

fn error(e: JudgeError) -> Response {
    match e {
        JudgeError::Invalid(why) if why.starts_with("no check") => {
            refused(StatusCode::NOT_FOUND, why)
        }
        JudgeError::Invalid(why) => refused(StatusCode::BAD_REQUEST, why),
        other => refused(StatusCode::INTERNAL_SERVER_ERROR, other.to_string()),
    }
}

async fn blocking(
    shared: Shared,
    work: impl FnOnce(&Shared) -> Result<Response, Response> + Send + 'static,
) -> Response {
    match tokio::task::spawn_blocking(move || work(&shared)).await {
        Ok(Ok(r) | Err(r)) => r,
        Err(e) => refused(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
    }
}

/// One check as you are shown it.
#[derive(Serialize)]
struct Shown {
    #[serde(flatten)]
    check: Check,
    /// The reply's text, when memory holds it.
    reply: Option<String>,
    about: String,
    outcomes: Vec<judge::Meaning>,
}

#[derive(Serialize)]
struct Listed {
    checks: Vec<Shown>,
    rubrics: Vec<Agreement>,
}

/// The judge's tables exist once a judge has run in this data folder.
fn judged_here(db: &Db) -> Result<bool, Response> {
    db.read_sql(|c| {
        c.query_row(
            "SELECT EXISTS (SELECT 1 FROM sqlite_schema WHERE name = 'judge_stops')",
            [],
            |r| r.get(0),
        )
    })
    .map_err(|e| refused(StatusCode::INTERNAL_SERVER_ERROR, e.0))
}

/// `GET /judge/checks`.
async fn list(State(shared): State<Shared>) -> Response {
    blocking(shared, |shared| {
        let db = shared.db();
        if !judged_here(db)? {
            return Ok(Json(Listed {
                checks: Vec::new(),
                rubrics: Vec::new(),
            })
            .into_response());
        }
        let memory = Memory::open(db)
            .map_err(|e| refused(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
        let held: Vec<Held> = checks::rubrics(db).map_err(error)?;
        let mut shown = Vec::new();
        for check in checks::pending(db).map_err(error)? {
            let rubric = held
                .iter()
                .find(|h| h.rubric == check.rubric && h.version == check.version);
            let reply = memory
                .record_text(&EventId::new(&check.record))
                .ok()
                .flatten()
                .map(|l| l.text);
            shown.push(Shown {
                about: rubric.map(|h| h.about.clone()).unwrap_or_default(),
                outcomes: rubric.map(|h| h.outcomes.clone()).unwrap_or_default(),
                reply,
                check,
            });
        }
        let mut rubrics = Vec::new();
        for h in &held {
            rubrics.push(checks::agreement(db, &h.rubric, h.version).map_err(error)?);
        }
        Ok(Json(Listed {
            checks: shown,
            rubrics,
        })
        .into_response())
    })
    .await
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Said {
    said: String,
}

#[derive(Serialize)]
struct Answered {
    check: Check,
    agreement: Agreement,
}

/// `POST /judge/checks/{id}`: `{"said": "<outcome>"}`.
async fn answer(
    State(shared): State<Shared>,
    Path(id): Path<String>,
    request: Request,
) -> Response {
    let said: Said = match axum::body::to_bytes(request.into_body(), BODY_LIMIT).await {
        Ok(bytes) => match serde_json::from_slice(&bytes) {
            Ok(s) => s,
            Err(e) => return refused(StatusCode::BAD_REQUEST, format!("the body: {e}")),
        },
        Err(e) => return refused(StatusCode::PAYLOAD_TOO_LARGE, e.to_string()),
    };
    blocking(shared, move |shared| {
        let db = shared.db();
        if !judged_here(db)? {
            return Err(refused(StatusCode::NOT_FOUND, format!("no check {id}")));
        }
        let check = checks::answer(db, &id, &said.said, shared.now()).map_err(error)?;
        let agreement = checks::agreement(db, &check.rubric, check.version).map_err(error)?;
        Ok(Json(Answered { check, agreement }).into_response())
    })
    .await
}
