//! The record types (§10 "One envelope for every record"): the types the importers write.
//! The kernel declares them as a base schema, so a pack names them in `on`, `emits`,
//! `governs`, `carries`, `void_if` and its predicates without owning them. A pack cannot
//! declare one. Their fields are the envelope's as the importers store them: a list or a
//! map is JSON text.

use std::collections::BTreeMap;
use std::sync::LazyLock;

use super::{EventTypeDef, FieldDef, ValueType};
use crate::nouns::EventType;

pub const MESSAGE: &str = "message";
pub const EVENT: &str = "event";
pub const TRANSACTION: &str = "transaction";
pub const DOCUMENT: &str = "document";

/// A field's name, type and unit.
type Field = (&'static str, ValueType, Option<&'static str>);

const fn text(name: &'static str) -> Field {
    (name, ValueType::Text, None)
}

const fn flag(name: &'static str) -> Field {
    (name, ValueType::Bool, None)
}

/// Every record has these: its version, how it arrived and where it was seen.
const ENVELOPE: &[Field] = &[
    ("version", ValueType::Number, Some("version")),
    text("method"),
    flag("untrusted_content"),
    text("seen_via"),
    text("fetched_at"),
    text("raw_ref"),
    text("edited_at"),
    text("attachments"),
];

const TYPES: &[(&str, &str, &[Field])] = &[
    (
        MESSAGE,
        "a message, sent or received",
        &[
            text("thread_id"),
            text("sender_id"),
            text("recipients"),
            text("subject"),
            text("body_text"),
            flag("is_from_self"),
        ],
    ),
    (
        EVENT,
        "a calendar event",
        &[
            text("sender_id"),
            text("title"),
            text("start"),
            text("end"),
            flag("all_day"),
            text("attendees"),
            text("responses"),
            text("body_text"),
            text("location"),
            text("recurrence"),
            text("status"),
        ],
    ),
    (
        TRANSACTION,
        "a transaction on an account",
        &[
            text("account"),
            text("date"),
            text("amount"),
            text("currency"),
            text("counterparty"),
            text("memo"),
            flag("pending"),
            ("source_line", ValueType::Number, Some("line")),
        ],
    ),
    (
        DOCUMENT,
        "a document or a file",
        &[
            text("sha256"),
            text("media_type"),
            text("title"),
            text("body_text"),
            ("pages", ValueType::Number, Some("pages")),
        ],
    ),
];

static RECORDS: LazyLock<BTreeMap<EventType, EventTypeDef>> = LazyLock::new(|| {
    TYPES
        .iter()
        .map(|(name, about, own)| {
            let fields = ENVELOPE
                .iter()
                .chain(own.iter())
                .map(|(field, value_type, unit)| {
                    let def = FieldDef {
                        value_type: *value_type,
                        unit: unit.map(str::to_owned),
                    };
                    ((*field).to_owned(), def)
                })
                .collect();
            let def = EventTypeDef {
                version: 1,
                about: (*about).to_owned(),
                fields,
            };
            (EventType::new(*name), def)
        })
        .collect()
});

/// Every record type, with its fields.
pub fn record_types() -> &'static BTreeMap<EventType, EventTypeDef> {
    &RECORDS
}

/// The kernel declares this event type: it is a record type.
pub fn is_record_type(event: &EventType) -> bool {
    RECORDS.contains_key(event)
}
