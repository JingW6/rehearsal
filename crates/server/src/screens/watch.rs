//! The UI may inspect or stop the active reader. Starting a reader requires
//! an explicit file, account and source at the CLI, never data from a page.
use super::*;
use serde_json::{Value, json};
use std::fs::File;
use std::io::{ErrorKind, Result};
use std::path::Path;

fn active(root: &Path) -> Result<bool> {
    let file = match File::options()
        .read(true)
        .write(true)
        .open(root.join(".watch.lock"))
    {
        Ok(f) => f,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(false),
        Err(e) => return Err(e),
    };
    match file.try_lock() {
        Ok(()) => Ok(false),
        Err(std::fs::TryLockError::WouldBlock) => Ok(true),
        Err(std::fs::TryLockError::Error(e)) => Err(e),
    }
}

fn status(root: &Path, stop: bool) -> Result<Value> {
    if !active(root)? {
        return Ok(json!({"state":"stopped"}));
    }
    let signal = root.join(".watch.stop");
    if stop
        && let Err(e) = File::create_new(&signal)
        && e.kind() != ErrorKind::AlreadyExists
    {
        return Err(e);
    }
    let bytes = std::fs::read(root.join(".watch.json")).unwrap_or_default();
    let state: Value = serde_json::from_slice(&bytes).unwrap_or_default();
    let label = if signal.exists() {
        "stopping"
    } else {
        match state["state"].as_str() {
            Some(s @ ("watching" | "waiting" | "error" | "paused")) => s,
            _ => "starting",
        }
    };
    Ok(json!({"state":label,"snapshots":state["snapshots"].as_u64().unwrap_or(0)}))
}
pub(super) async fn view(State(s): State<Shared>, stop: bool) -> Response {
    blocking(s, move |s| {
        let state = status(s.root(), stop)
            .map_err(|_| failed("Check the local watcher with rehearsal watch status.".into()))?;
        Ok(Json(state).into_response())
    })
    .await
}
