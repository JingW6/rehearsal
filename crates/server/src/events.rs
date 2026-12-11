//! The event stream (design §06, row "Server and screens": progress over server-sent
//! events). A client opens `GET /events` and is told what changes as it happens: a
//! `hello` when it connects, then events such as `job` (a scheduled job ran) and
//! `settings` (the file was read again). A later package publishes its own through
//! [`Events::publish`].

use std::convert::Infallible;

use axum::extract::State;
use axum::response::sse::{Event as SseEvent, KeepAlive, Sse};
use futures_util::stream::{self, Stream, StreamExt};
use serde::Serialize;
use tokio::sync::broadcast;

use crate::Shared;

/// One event: its name and its data.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Event {
    pub kind: String,
    pub data: serde_json::Value,
}

/// Where events are published. A client that falls behind skips what it missed.
#[derive(Clone, Debug)]
pub struct Events(broadcast::Sender<Event>);

impl Default for Events {
    fn default() -> Events {
        Events(broadcast::channel(256).0)
    }
}

impl Events {
    /// Send an event to every open stream. With none open, it goes nowhere.
    pub fn publish(&self, kind: &str, data: serde_json::Value) {
        let _ = self.0.send(Event {
            kind: kind.to_owned(),
            data,
        });
    }

    fn subscribe(&self) -> broadcast::Receiver<Event> {
        self.0.subscribe()
    }
}

/// `GET /events`. The stream ends when the server stops.
pub(crate) async fn stream(
    State(shared): State<Shared>,
) -> Sse<impl Stream<Item = Result<SseEvent, Infallible>>> {
    let hello = SseEvent::default()
        .event("hello")
        .data(serde_json::json!({ "version": shared.info().version }).to_string());
    let receiver = shared.events().subscribe();
    let later = stream::unfold(receiver, |mut receiver| async move {
        loop {
            match receiver.recv().await {
                Ok(event) => {
                    let sse = SseEvent::default()
                        .event(&event.kind)
                        .data(event.data.to_string());
                    return Some((Ok(sse), receiver));
                }
                Err(broadcast::error::RecvError::Lagged(_)) => continue,
                Err(broadcast::error::RecvError::Closed) => return None,
            }
        }
    });
    let events = stream::once(async { Ok(hello) })
        .chain(later)
        .take_until(shared.stopping());
    Sse::new(events).keep_alive(KeepAlive::default())
}
