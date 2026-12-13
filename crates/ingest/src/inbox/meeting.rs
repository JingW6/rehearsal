//! The speakers of a recording filed as a meeting (package 6.2, sentence 10).
//!
//! Speakers stay "speaker 1" and "speaker 2" until you say who they are: the app never
//! links a voice to a person by itself. It suggests names only from the people on the
//! calendar invite of a meeting at the same time, those whose address is linked to a
//! person, and a suggestion is only that. A name is a person an address is linked to,
//! never a bare address. A name you give is kept for that meeting alone; the turns keep their labels,
//! so what is taken from them stays in the "maybe" list.

use kernel::nouns::{EntityId, EventId, Time};
use serde::Serialize;
use sources::files::audio::label;
use store::rusqlite::{OptionalExtension, params};

use super::{Inbox, refused};
use crate::identity::Identities;
use crate::{IngestError, Result};

/// One voice of a meeting.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Speaker {
    pub speaker: u32,
    /// "speaker 1".
    pub label: String,
    /// The person you said it is; none until you do.
    pub named: Option<EntityId>,
}

/// A person on the calendar invite of a meeting held at the same time.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Suggestion {
    /// Their address, as the invite lists it.
    pub attendee: String,
    /// The person the address is linked to.
    pub entity: EntityId,
}

fn text_field(fields: &serde_json::Value, name: &str) -> Option<String> {
    fields.get(name).and_then(|v| v.as_str()).map(str::to_owned)
}

fn attendees(fields: &serde_json::Value) -> Vec<String> {
    text_field(fields, "attendees")
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_default()
}

fn span(fields: &serde_json::Value) -> Option<(Time, Time)> {
    let start = Time::parse(&text_field(fields, "start")?).ok()?;
    let end = text_field(fields, "end")
        .and_then(|t| Time::parse(&t).ok())
        .unwrap_or(start);
    Some((start, end))
}

impl Inbox<'_> {
    /// The meeting event of a filed recording, and its fields.
    fn meeting_of(&self, id: &str) -> Result<(EventId, serde_json::Value)> {
        let item = self.item(id)?;
        let meeting = item
            .meeting
            .ok_or_else(|| refused(format!("{} was not filed as a meeting", item.name)))?;
        let fields: String = self
            .db
            .read_sql(|c| {
                c.query_row(
                    "SELECT fields FROM observed WHERE id = ?1 AND erased = 0",
                    [&meeting],
                    |r| r.get(0),
                )
                .optional()
            })?
            .ok_or_else(|| refused("the meeting is no longer held"))?;
        let fields = serde_json::from_str(&fields)
            .map_err(|e| IngestError::Store(format!("meeting fields: {e}")))?;
        Ok((EventId::new(meeting), fields))
    }

    /// The voices of a meeting, and the names you gave.
    pub fn speakers(&self, id: &str) -> Result<Vec<Speaker>> {
        let (_, fields) = self.meeting_of(id)?;
        let named: Vec<(u32, String)> = self.db.read_sql(|c| {
            let mut q = c.prepare("SELECT speaker, entity FROM inbox_speakers WHERE item = ?1")?;
            q.query_map([id], |r| Ok((r.get(0)?, r.get(1)?)))?.collect()
        })?;
        let count = u32::try_from(attendees(&fields).len()).unwrap_or(0);
        Ok((1..=count)
            .map(|speaker| Speaker {
                speaker,
                label: label(speaker),
                named: named
                    .iter()
                    .find(|(s, _)| *s == speaker)
                    .map(|(_, e)| EntityId::new(e.clone())),
            })
            .collect())
    }

    /// The people on the invite of any calendar event held at the same time as the
    /// meeting. No one else is suggested.
    pub fn suggestions(&self, id: &str) -> Result<Vec<Suggestion>> {
        let (meeting, fields) = self.meeting_of(id)?;
        let Some((start, end)) = span(&fields) else {
            return Ok(Vec::new());
        };
        let events: Vec<String> = self.db.read_sql(|c| {
            let mut q = c.prepare(
                // An event's time is when it last changed; its start and end are
                // fields, written in UTC, so they compare as text.
                "SELECT fields FROM observed WHERE type = 'event' AND erased = 0 AND deleted = 0
                   AND id != ?1 AND json_extract(fields, '$.start') <= ?2
                   AND coalesce(json_extract(fields, '$.end'), json_extract(fields, '$.start')) >= ?3
                   AND NOT EXISTS (SELECT 1 FROM observed n WHERE n.supersedes = observed.id)",
            )?;
            q.query_map(
                params![meeting.as_str(), end.to_string(), start.to_string()],
                |r| r.get(0),
            )?
            .collect()
        })?;
        let identities = Identities::open(self.db)?;
        let mut found: Vec<Suggestion> = Vec::new();
        for text in events {
            let Ok(event) = serde_json::from_str::<serde_json::Value>(&text) else {
                continue;
            };
            let Some((s, e)) = span(&event) else {
                continue;
            };
            let invited = attendees(&event);
            // Another recording's meeting lists voices, not people.
            if s > end || e < start || invited.iter().all(|a| a.starts_with("speaker ")) {
                continue;
            }
            for attendee in invited {
                // An address linked to no one is not a person to suggest.
                let Some(entity) = identities.entity_of(&attendee)? else {
                    continue;
                };
                if found
                    .iter()
                    .any(|f| f.attendee == attendee || f.entity == entity)
                {
                    continue;
                }
                found.push(Suggestion { attendee, entity });
            }
        }
        Ok(found)
    }

    /// Whether the app knows `who` as a person: an address is linked to them.
    fn is_person(&self, who: &EntityId) -> Result<bool> {
        Ok(!Identities::open(self.db)?.handles_of(who)?.is_empty())
    }

    /// You say who a voice is. Only this links a speaker to a person, and only in this
    /// meeting.
    pub fn name_speaker(
        &self,
        id: &str,
        speaker: u32,
        who: &EntityId,
        now: Time,
    ) -> Result<Speaker> {
        let speakers = self.speakers(id)?;
        if !speakers.iter().any(|s| s.speaker == speaker) {
            return Err(refused(format!("the meeting has no {}", label(speaker))));
        }
        if who.as_str().trim().is_empty() {
            return Err(refused("say who the speaker is"));
        }
        if !self.is_person(who)? {
            return Err(refused(format!(
                "{} is not a person the app knows: link an address to them first",
                who.as_str()
            )));
        }
        self.db.write_sql(|tx| {
            tx.execute(
                "INSERT INTO inbox_speakers (item, speaker, entity, named_at) VALUES (?1, ?2, ?3, ?4)
                 ON CONFLICT (item, speaker) DO UPDATE SET entity = ?3, named_at = ?4",
                params![id, speaker, who.as_str(), now.0],
            )
        })?;
        Ok(Speaker {
            speaker,
            label: label(speaker),
            named: Some(who.clone()),
        })
    }
}
