//! The persona builder (Build 3; design §02 rules 01 and 02, §07 "Retrieval"): a card
//! made from the person's own words, retrieved for the situation.
//!
//! What goes in, and only this:
//!
//! - Rows from the beliefs about the person that are active at the frame, each "when
//!   this, they did that" with a count and dates. A candidate never goes in; nor does a
//!   belief known only after the frame, or one drawn from a record dated at or after it.
//! - Lines the person wrote, retrieved for the situation, dated before the frame and
//!   stored by it. Lines others wrote stay out: the card is their words, not yours.
//!
//! Nothing here reads or writes a trait, a type or a description of character. Trait
//! estimates are off (§02 row 5), and this builder has no switch that turns them on.

use std::collections::{BTreeMap, BTreeSet};

use gateway::{Content, Label, Rule, Settings};
use kernel::nouns::{BeliefId, BeliefState, EntityId, EventId, SourceId, Time};
use store::rusqlite::OptionalExtension;

use crate::belief::{BeliefOrigin, Filter, Held};
use crate::episode::Line;
use crate::retrieve::{Item, Purpose, Query};
use crate::text::day;
use crate::{Memory, MemoryError, Result};

/// What a persona is built for.
#[derive(Clone, Debug, PartialEq)]
pub struct Situation {
    pub person: EntityId,
    /// The situation in your words, or the message you would send: what retrieval looks
    /// for among the person's own words.
    pub text: String,
    /// The frame. Nothing dated at or after it, and nothing recorded after it, is read.
    pub frame: Time,
    /// The prompt budget, in tokens.
    pub budget: usize,
    /// Trust per source, from 0 to 1; a source not named is trusted fully.
    pub trust: BTreeMap<SourceId, f64>,
}

/// One row of a persona's card: in this situation, they did this, this often, from then
/// to then.
#[derive(Clone, Debug, PartialEq)]
pub struct PersonaRow {
    pub belief: BeliefId,
    pub situation: String,
    pub behaviour: String,
    /// Records for it, and against it.
    pub count: u32,
    pub against: u32,
    pub first: Time,
    pub last: Time,
    pub origin: BeliefOrigin,
    /// The records it was drawn from, with their dates.
    pub records: Vec<(EventId, Time)>,
    /// For a belief drawn by a model: the label of the reply it came from.
    label: Option<Label>,
}

impl PersonaRow {
    fn line(&self) -> String {
        format!(
            "When {}: {} ({} for, {} against, {} to {}).",
            flat(&self.situation),
            flat(&self.behaviour),
            self.count,
            self.against,
            day(self.first),
            day(self.last)
        )
    }
}

/// A persona's card as of a frame: rows of behaviour by situation, and the person's own
/// words retrieved for the situation.
#[derive(Clone, Debug, PartialEq)]
pub struct Persona {
    pub person: EntityId,
    pub frame: Time,
    pub rows: Vec<PersonaRow>,
    /// Lines the person wrote, oldest first.
    pub words: Vec<Line>,
}

/// One line of text: no line breaks inside.
fn flat(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

impl Persona {
    fn head(&self) -> String {
        format!(
            "{} as of {}: what they did, by situation, from their own record.",
            self.person,
            day(self.frame)
        )
    }

    fn word_line(l: &Line) -> String {
        format!("{}: {}", day(l.at), flat(&l.text))
    }

    /// The card as one text, as a persona prompt carries it.
    pub fn text(&self) -> String {
        let mut out = self.head();
        out.push('\n');
        for r in &self.rows {
            out.push_str("- ");
            out.push_str(&r.line());
            out.push('\n');
        }
        if !self.words.is_empty() {
            out.push_str(&format!("Their own words, before {}:\n", day(self.frame)));
            for l in &self.words {
                out.push_str("- ");
                out.push_str(&Self::word_line(l));
                out.push('\n');
            }
        }
        out
    }

    /// The card as prompt content: each row as your words or as model-derived text with
    /// its label, and each line as the record it is, so the gateway applies each one's
    /// rule.
    pub fn contents(&self) -> Vec<Content> {
        let mut out = vec![Content::own(self.head())];
        for r in &self.rows {
            out.push(match (&r.origin, &r.label) {
                (BeliefOrigin::Inferred, Some(label)) => Content::derived(r.line(), label),
                (BeliefOrigin::Inferred, None) => Content::derived(r.line(), &Label::default()),
                (BeliefOrigin::Stated, _) => Content::own(r.line()),
            });
        }
        for l in &self.words {
            out.push(Content::record(
                l.source.clone(),
                l.record.as_str(),
                Self::word_line(l),
            ));
        }
        out
    }

    /// The records the card was drawn from, with their dates, in time order.
    pub fn drawn_from(&self) -> Vec<(EventId, Time)> {
        let mut out: BTreeSet<(Time, EventId)> = BTreeSet::new();
        for r in &self.rows {
            out.extend(r.records.iter().map(|(e, at)| (*at, e.clone())));
        }
        out.extend(self.words.iter().map(|l| (l.at, l.record.clone())));
        out.into_iter().map(|(at, e)| (e, at)).collect()
    }

    /// The label of the card as one text: the strictest rule of anything in it, and the
    /// sources of all of it. A source the settings do not name is work data.
    pub fn label(&self, settings: &Settings) -> Label {
        let mut rule = Rule::Personal;
        let mut sources: BTreeSet<SourceId> = BTreeSet::new();
        for l in &self.words {
            let work = settings.sources.get(&l.source).is_none_or(|s| s.work);
            if work {
                rule = Rule::Work;
            }
            sources.insert(l.source.clone());
        }
        for label in self.rows.iter().filter_map(|r| r.label.as_ref()) {
            rule = rule.max(label.rule());
            sources.extend(label.sources().iter().cloned());
        }
        serde_json::from_value(serde_json::json!({ "rule": rule, "sources": sources }))
            .expect("a label is a rule and sources")
    }
}

impl Memory<'_> {
    /// Build a person's persona for a situation, as of the frame.
    pub fn persona(&self, s: &Situation) -> Result<Persona> {
        if s.text.trim().is_empty() {
            return Err(MemoryError::Invalid(
                "a persona is built for a situation; describe it".into(),
            ));
        }
        let frame = s.frame;
        let usable = |h: &Held| {
            let b = h.current();
            b.state == BeliefState::Active
                && b.recorded_at <= frame
                && b.valid_from < frame
                && b.valid_until.is_none_or(|u| frame < u)
                && h.links.iter().all(|l| l.at < frame)
        };
        let held: BTreeMap<BeliefId, Held> = self
            .load(Filter::About(&s.person), frame)?
            .into_iter()
            .filter(|h| usable(h))
            .map(|h| (h.id().clone(), h))
            .collect();

        let found = self.retrieve(&Query {
            about: s.person.clone(),
            text: s.text.clone(),
            as_of: frame,
            budget: s.budget,
            purpose: Purpose::Voice,
            trust: s.trust.clone(),
            record_use: false,
        })?;
        let mut chosen: BTreeSet<&BeliefId> = BTreeSet::new();
        let mut words: BTreeMap<(Time, EventId), Line> = BTreeMap::new();
        for item in &found.items {
            match item {
                Item::Belief(v) => {
                    chosen.insert(&v.belief.id);
                }
                Item::Episode {
                    lines, recorded_at, ..
                } if *recorded_at <= frame => {
                    for l in lines
                        .iter()
                        .filter(|l| l.from == s.person.as_str() && l.at < frame)
                    {
                        words.insert((l.at, l.record.clone()), l.clone());
                    }
                }
                Item::Episode { .. } => {}
            }
        }
        if found.whole {
            chosen.extend(held.keys());
        }

        let mut rows = Vec::new();
        for (id, h) in &held {
            if !chosen.contains(id) {
                continue;
            }
            let row = self.row_from(h);
            rows.push(PersonaRow {
                belief: id.clone(),
                situation: row.situation,
                behaviour: row.behaviour,
                count: row.count,
                against: row.against,
                first: row.first,
                last: row.last,
                origin: h.origin,
                records: h.links.iter().map(|l| (l.record.clone(), l.at)).collect(),
                label: match h.origin {
                    BeliefOrigin::Inferred => self.claim_label(id)?,
                    BeliefOrigin::Stated => None,
                },
            });
        }
        rows.sort_by(|a, b| {
            (a.situation.as_str(), a.behaviour.as_str(), &a.belief).cmp(&(
                b.situation.as_str(),
                b.behaviour.as_str(),
                &b.belief,
            ))
        });
        Ok(Persona {
            person: s.person.clone(),
            frame,
            rows,
            words: words.into_values().collect(),
        })
    }

    /// The label stored with a claim drawn from a model's reply.
    fn claim_label(&self, id: &BeliefId) -> Result<Option<Label>> {
        let label: Option<Option<String>> = self.db.read_sql(|c| {
            c.query_row(
                "SELECT label FROM memory_claims WHERE belief = ?1",
                [id.as_str()],
                |r| r.get(0),
            )
            .optional()
        })?;
        Ok(label.flatten().and_then(|l| serde_json::from_str(&l).ok()))
    }

    /// The text of a stored record, with its source and its author: the line the
    /// record holds in the first episode that stored it.
    pub fn record_text(&self, record: &EventId) -> Result<Option<Line>> {
        Ok(self.db.read_sql(|c| {
            c.query_row(
                "SELECT l.record, l.source, l.at, l.author, l.text
                 FROM memory_lines l JOIN memory_episodes e ON e.id = l.episode
                 WHERE l.record = ?1 ORDER BY e.recorded_at, l.n LIMIT 1",
                [record.as_str()],
                |r| {
                    Ok(Line {
                        record: EventId::new(r.get::<_, String>(0)?),
                        source: SourceId::new(r.get::<_, String>(1)?),
                        at: Time(r.get(2)?),
                        from: r.get(3)?,
                        text: r.get(4)?,
                    })
                },
            )
            .optional()
        })?)
    }
}
