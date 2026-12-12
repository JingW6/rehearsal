//! Who a record is from, which sources carry a person, and the reply observer (§08
//! "Settling silence").
//!
//! A record follows the envelope of §10: a message has type `message`, and its fields
//! hold `is_from_self`, `sender_id`, `recipients` (JSON text, `{"to": [], "cc": []}`) and
//! `seen_via` (JSON text, a list of `{"source", "account_id", "native_id"}`). A source in
//! `seen_via` is named as its cursor is.
//!
//! A record is from an entity when it is not from you and its sender's handle is one of
//! the entity's keys. When the world knows no owner for the sender, or the record has no
//! sender, it is from every entity it names.

use std::collections::{BTreeMap, BTreeSet};

use kernel::api::Observer;
use kernel::engine::World;
use kernel::ledger::ObserverKey;
use kernel::nouns::{EntityId, Event, EventType, Span, Time, Value};
use kernel::questions::{Log, Question, Reading, VoidReason};

/// The observer a question template names to be settled by a reply: "a message from the
/// subject arrives in the window".
pub const REPLY: &str = "scoring/reply";

/// The reply observer's version. Raise it whenever what [`ReplyObserver`] reads, or how
/// it reads it, changes: the set-up key names it, so the change starts a new track record.
pub const REPLY_VERSION: &str = "1";

/// The envelope's type for a message (§10).
pub const MESSAGE: &str = "message";

/// The reply observer as a set-up key names it: its version, and the messages it reads.
pub fn reply_key() -> ObserverKey {
    ObserverKey {
        observer: REPLY.into(),
        version: REPLY_VERSION.into(),
        reads: vec![EventType::new(MESSAGE)],
    }
}

/// How far back a source counts as one that carries a person (§08 "Settling silence").
pub const CARRIER_DAYS: i64 = 90;

/// An address, a name or an account as a handle: lower case, runs of space made one.
pub fn handle(text: &str) -> String {
    text.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

/// Every entity's handles, from the keys it is identified by across sources.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Handles {
    owner: BTreeMap<String, EntityId>,
}

impl Handles {
    pub fn of_world(world: &World) -> Handles {
        let mut owner = BTreeMap::new();
        for entity in world.entities.values() {
            for key in entity.keys.values() {
                owner.insert(handle(key), entity.id.clone());
            }
        }
        Handles { owner }
    }

    /// The entity a handle belongs to.
    pub fn owner(&self, text: &str) -> Option<&EntityId> {
        self.owner.get(&handle(text))
    }
}

/// The record says you wrote it.
pub fn is_from_self(e: &Event) -> bool {
    e.fields.get("is_from_self") == Some(&Value::Bool(true))
}

/// The entity whose handle sent the record, if the world knows it. Never you.
pub fn sent_by<'h>(e: &Event, handles: &'h Handles) -> Option<&'h EntityId> {
    if is_from_self(e) {
        return None;
    }
    handles.owner(e.fields.get("sender_id")?.as_text()?)
}

/// The record is from `subject`.
pub fn is_from(e: &Event, subject: &EntityId, handles: &Handles) -> bool {
    if is_from_self(e) {
        return false;
    }
    let sender = e.fields.get("sender_id").and_then(Value::as_text);
    match sender.and_then(|s| handles.owner(s)) {
        Some(owner) => owner == subject,
        None => e.touches(subject),
    }
}

/// The record is from `subject`, is sent to it, or names it.
pub fn is_about(e: &Event, subject: &EntityId, handles: &Handles) -> bool {
    e.touches(subject)
        || is_from(e, subject, handles)
        || recipients(e)
            .iter()
            .any(|h| handles.owner(h) == Some(subject))
}

/// The handles a message was sent to.
pub fn recipients(e: &Event) -> Vec<String> {
    let Some(text) = e.fields.get("recipients").and_then(Value::as_text) else {
        return Vec::new();
    };
    let Ok(json) = serde_json::from_str::<serde_json::Value>(text) else {
        return Vec::new();
    };
    ["to", "cc"]
        .iter()
        .filter_map(|k| json.get(k)?.as_array().cloned())
        .flatten()
        .filter_map(|v| v.as_str().map(handle))
        .collect()
}

/// The sources a record was seen via.
pub fn sources_of(e: &Event) -> Vec<String> {
    let Some(text) = e.fields.get("seen_via").and_then(Value::as_text) else {
        return Vec::new();
    };
    let Ok(json) = serde_json::from_str::<serde_json::Value>(text) else {
        return Vec::new();
    };
    json.as_array()
        .into_iter()
        .flatten()
        .filter_map(|v| v.get("source")?.as_str().map(str::to_owned))
        .collect()
}

/// The sources that carried a record from `subject`, other than yours, in the 90 days
/// before `before`. Only records dated before `before` are read.
pub fn carriers<'e>(
    events: impl IntoIterator<Item = &'e Event>,
    subject: &EntityId,
    before: Time,
    handles: &Handles,
) -> BTreeSet<String> {
    let since = before.plus(Span(-CARRIER_DAYS * 86_400));
    events
        .into_iter()
        .filter(|e| since <= e.at && e.at < before && is_from(e, subject, handles))
        .flat_map(sources_of)
        .collect()
}

/// "A message from the subject arrives in the window": `yes` at the first one, `no` once
/// every source that could carry it is read past the due time, void after the grace
/// when none is. A void condition of the question in the window before the answer voids
/// it, as the kernel's predicates do.
pub struct ReplyObserver<'h> {
    pub subject: EntityId,
    pub opened: Time,
    pub due: Time,
    pub grace: Span,
    pub void_if: Vec<EventType>,
    pub handles: &'h Handles,
}

impl<'h> ReplyObserver<'h> {
    pub fn for_question(q: &Question, handles: &'h Handles) -> ReplyObserver<'h> {
        ReplyObserver {
            subject: q.subject.clone(),
            opened: q.opened,
            due: q.due,
            grace: q.grace,
            void_if: q.void_if.iter().map(|v| v.event.clone()).collect(),
            handles,
        }
    }
}

impl Observer for ReplyObserver<'_> {
    fn read(&self, log: &Log) -> Reading {
        let mut window: Vec<&Event> = log
            .events
            .iter()
            .filter(|e| self.opened < e.at && e.at <= self.due)
            .collect();
        window.sort_by(|a, b| (a.at, &a.id).cmp(&(b.at, &b.id)));
        let from =
            |e: &&Event| e.kind.as_str() == MESSAGE && is_from(e, &self.subject, self.handles);
        let reply = window.iter().find(|e| from(e) && !e.erased).copied();
        // The question's own void condition, if it came before the answer.
        if let Some(void) = window
            .iter()
            .find(|e| self.void_if.contains(&e.kind) && is_about(e, &self.subject, self.handles))
            && reply.is_none_or(|r| void.at <= r.at)
        {
            return Reading::Void(VoidReason::Condition(void.kind.to_string()));
        }
        match reply {
            Some(r) => Reading::Value {
                value: Value::Text("yes".into()),
                cites: vec![r.id.clone()],
            },
            None if window.iter().any(|e| e.erased && from(e)) => Reading::Void(VoidReason::Erased),
            None if log.read_to >= self.due => Reading::Value {
                value: Value::Text("no".into()),
                cites: Vec::new(),
            },
            None if log.now > self.due.plus(self.grace) => Reading::Void(VoidReason::NotObservable),
            None => Reading::NotYet,
        }
    }
}
