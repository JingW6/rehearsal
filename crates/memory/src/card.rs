//! Cards (Builds 7, 13, 16; design §07 "Card · versioned DB rows"): what is held about a
//! person, as versioned rows in the database, with a Markdown export on request. Each row
//! names a situation, a behaviour, a count and dates; a row nothing could contradict, or
//! that fits anyone, is not saved. A card version is never changed: an edit is a new
//! version. Which edits are applied is package 3.2's gate.
//!
//! Stated goals are dated rows with the person's own words. None is inferred: a goal is
//! kept only with a quote that is in a stored record the person wrote.

use std::collections::BTreeSet;

use kernel::nouns::{BeliefId, BeliefState, EntityId, EventId, Time};
use serde::{Deserialize, Serialize};
use store::rusqlite::params;

use crate::belief::{BeliefOrigin, Filter, Held};
use crate::checkable::unsaveable;
use crate::text::{cell, day, list};
use crate::{Memory, MemoryError, Result};

/// A card's source record, on the source clock and the first-import clock.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Evidence {
    pub record: EventId,
    pub at: Time,
    pub recorded_at: Time,
}

/// One row of a card: in this situation, this behaviour, seen this often, from then to
/// then.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CardRow {
    pub belief: BeliefId,
    pub situation: String,
    pub behaviour: String,
    /// Records for it, and against it.
    pub count: u32,
    pub against: u32,
    pub first: Time,
    pub last: Time,
    pub confidence: f64,
    pub state: BeliefState,
}

/// A goal the person stated, kept with their words.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Goal {
    pub about: EntityId,
    pub goal: String,
    /// Their words, exactly as the record holds them.
    pub quote: String,
    pub record: EventId,
    pub said_at: Time,
}

/// One version of a person's card.
#[derive(Clone, Debug, PartialEq)]
pub struct Card {
    pub entity: EntityId,
    pub version: u32,
    pub rows: Vec<CardRow>,
    pub goals: Vec<Goal>,
    pub reason: String,
    pub recorded_at: Time,
}

/// A row that was not saved, and why.
#[derive(Clone, Debug, PartialEq)]
pub struct Dropped {
    pub situation: String,
    pub behaviour: String,
    pub why: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct CardWritten {
    pub version: u32,
    pub dropped: Vec<Dropped>,
}

#[derive(Serialize, Deserialize)]
struct Stored {
    rows: Vec<CardRow>,
    goals: Vec<Goal>,
}

fn state_name(state: BeliefState) -> &'static str {
    match state {
        BeliefState::Candidate => "candidate",
        BeliefState::Active => "active",
        BeliefState::Closed => "closed",
    }
}

impl Memory<'_> {
    /// Resolve the records behind a card's rows and quotes in one read. An observed
    /// record can predate its extraction into memory. For records supplied directly
    /// as episodes, the earliest episode is the first evidence of availability.
    pub fn card_evidence(
        &self,
        entity: &EntityId,
        records: &[(EventId, Time)],
    ) -> Result<Vec<Evidence>> {
        let wanted: BTreeSet<_> = records.iter().map(|(id, at)| (*at, id)).collect();
        if wanted.is_empty() {
            return Ok(Vec::new());
        }
        let ids = list(&wanted.iter().map(|(_, id)| id.as_str()).collect::<Vec<_>>());
        let evidence: Vec<Evidence> = self.db.read_sql(|c| {
            let mut q = c.prepare(
                "SELECT l.record, l.at, coalesce(o.recorded_at, min(e.recorded_at))
                 FROM memory_lines l JOIN memory_episodes e ON e.id = l.episode
                 JOIN memory_people p ON p.episode = e.id
                 LEFT JOIN observed o ON o.id = l.record
                 WHERE p.entity = ?1 AND l.record IN (SELECT value FROM json_each(?2))
                   AND (o.id IS NULL OR (o.at = l.at AND NOT o.erased AND NOT o.deleted))
                 GROUP BY l.at, l.record ORDER BY l.at, l.record",
            )?;
            q.query_map(params![entity.as_str(), ids], |r| {
                Ok(Evidence {
                    record: EventId::new(r.get::<_, String>(0)?),
                    at: Time(r.get(1)?),
                    recorded_at: Time(r.get(2)?),
                })
            })?
            .collect()
        })?;
        if evidence.iter().map(|e| (e.at, &e.record)).ne(wanted) {
            return Err(MemoryError::Refused(format!(
                "the evidence for {entity}'s card is missing or has inconsistent dates"
            )));
        }
        Ok(evidence)
    }

    pub(crate) fn row_from(&self, h: &Held) -> CardRow {
        let v = self.view(h);
        let stated = u32::from(h.origin == BeliefOrigin::Stated);
        let start = h.versions[0].valid_from;
        CardRow {
            belief: v.belief.id.clone(),
            situation: v.claim.situation.clone(),
            behaviour: v.claim.behaviour.clone(),
            count: v.support as u32 + stated,
            against: v.against as u32,
            first: v.first_seen.unwrap_or(start),
            last: v.last_seen.unwrap_or(start),
            confidence: v.belief.confidence,
            state: v.belief.state,
        }
    }

    /// A belief as a card row, as known at `at`.
    pub fn row_of(&self, belief: &BeliefId, at: Time) -> Result<CardRow> {
        match self.held(belief, at)? {
            Some(h) => Ok(self.row_from(&h)),
            None => Err(MemoryError::Invalid(format!("no belief {belief} is held"))),
        }
    }

    /// The rows the beliefs about a person make at `at`: every belief not closed.
    pub fn rows_of(&self, entity: &EntityId, at: Time) -> Result<Vec<CardRow>> {
        Ok(self
            .load(Filter::About(entity), at)?
            .iter()
            .filter(|h| h.current().state != BeliefState::Closed)
            .map(|h| self.row_from(h))
            .collect())
    }

    /// Write a new version of a person's card. Rows that are not checkable, carry no
    /// count or dates, or fit anyone are dropped, each with its reason. The goals stated
    /// by now go with it.
    pub fn write_card(
        &self,
        entity: &EntityId,
        rows: Vec<CardRow>,
        reason: &str,
        now: Time,
    ) -> Result<CardWritten> {
        let w = self.lock();
        let _g = w.hold();
        self.write_card_held(entity, rows, reason, now)
    }

    pub(crate) fn write_card_held(
        &self,
        entity: &EntityId,
        rows: Vec<CardRow>,
        reason: &str,
        now: Time,
    ) -> Result<CardWritten> {
        let mut kept = Vec::new();
        let mut dropped = Vec::new();
        for row in rows {
            let why = match unsaveable(
                &row.situation,
                &row.behaviour,
                row.count,
                row.first,
                row.last,
            ) {
                Some(why) => Some(why),
                None => self.fits_anyone(entity, &row.situation, &row.behaviour)?,
            };
            match why {
                Some(why) => dropped.push(Dropped {
                    situation: row.situation,
                    behaviour: row.behaviour,
                    why,
                }),
                None => kept.push(row),
            }
        }
        let stored = Stored {
            rows: kept,
            goals: self.goals(entity, now)?,
        };
        let json = serde_json::to_string(&stored).expect("a card serializes");
        let version = self.db.write_sql(|tx| {
            let last: Option<u32> = tx.query_row(
                "SELECT max(version) FROM memory_cards WHERE entity = ?1",
                [entity.as_str()],
                |r| r.get(0),
            )?;
            let version = last.unwrap_or(0) + 1;
            tx.execute(
                "INSERT INTO memory_cards (entity, version, card, reason, recorded_at)
                 VALUES (?1, ?2, ?3, ?4, ?5)",
                params![entity.as_str(), version, json, reason, now.0],
            )?;
            Ok(version)
        })?;
        Ok(CardWritten { version, dropped })
    }

    fn cards_where(&self, entity: &EntityId, cond: &str, at: i64) -> Result<Vec<Card>> {
        let rows: Vec<(u32, String, String, i64)> = self.db.read_sql(|c| {
            let mut q = c.prepare(&format!(
                "SELECT version, card, reason, recorded_at FROM memory_cards
                 WHERE entity = ?1 AND {cond} ORDER BY version"
            ))?;
            q.query_map(params![entity.as_str(), at], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
            })?
            .collect()
        })?;
        rows.into_iter()
            .map(|(version, card, reason, recorded)| {
                let stored: Stored = serde_json::from_str(&card)
                    .map_err(|e| MemoryError::Store(format!("card {entity} v{version}: {e}")))?;
                Ok(Card {
                    entity: entity.clone(),
                    version,
                    rows: stored.rows,
                    goals: stored.goals,
                    reason,
                    recorded_at: Time(recorded),
                })
            })
            .collect()
    }

    /// The card as of a time: the last version stored by then.
    pub fn card(&self, entity: &EntityId, as_of: Time) -> Result<Option<Card>> {
        Ok(self
            .cards_where(entity, "recorded_at <= ?2", as_of.0)?
            .pop())
    }

    /// Every version of a person's card, oldest first.
    pub fn cards(&self, entity: &EntityId) -> Result<Vec<Card>> {
        self.cards_where(entity, "?2 = ?2", 0)
    }

    /// A stored card version as Markdown.
    pub fn markdown(&self, entity: &EntityId, version: u32) -> Result<String> {
        let Some(card) = self
            .cards_where(entity, "version = ?2", i64::from(version))?
            .pop()
        else {
            return Err(MemoryError::Invalid(format!(
                "{entity} has no card version {version}"
            )));
        };
        Ok(render(&card))
    }

    /// Keep a goal the person stated. The quote must be their words in a stored record
    /// they wrote, said when the record says: a goal is never inferred.
    pub fn state_goal(&self, goal: &Goal, now: Time) -> Result<()> {
        let w = self.lock();
        let _g = w.hold();
        let refuse = |why: String| Err(MemoryError::Refused(why));
        if goal.goal.trim().is_empty() || goal.quote.trim().is_empty() {
            return refuse("a goal is kept with the words that state it".into());
        }
        let Some((line, _, _)) = self.line_about(&goal.record, &goal.about)? else {
            return refuse(format!(
                "record {} is not a stored record about {}",
                goal.record, goal.about
            ));
        };
        if line.from != goal.about.as_str() {
            return refuse(format!(
                "record {} was not written by {}",
                goal.record, goal.about
            ));
        }
        if !line.text.contains(&goal.quote) {
            return refuse(format!(
                "the quote is not in record {}: a goal is kept only as stated",
                goal.record
            ));
        }
        if line.at != goal.said_at {
            return refuse(format!("record {} was written at {}", goal.record, line.at));
        }
        self.db.write_sql(|tx| {
            tx.execute(
                "INSERT OR IGNORE INTO memory_goals (entity, goal, quote, record, said_at, recorded_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                params![
                    goal.about.as_str(),
                    goal.goal,
                    goal.quote,
                    goal.record.as_str(),
                    goal.said_at.0,
                    now.0
                ],
            )
        })?;
        Ok(())
    }

    /// The goals a person stated, kept by `as_of`.
    pub fn goals(&self, entity: &EntityId, as_of: Time) -> Result<Vec<Goal>> {
        Ok(self.db.read_sql(|c| {
            let mut q = c.prepare(
                "SELECT goal, quote, record, said_at FROM memory_goals
                 WHERE entity = ?1 AND recorded_at <= ?2 ORDER BY said_at, record, quote",
            )?;
            q.query_map(params![entity.as_str(), as_of.0], |r| {
                Ok(Goal {
                    about: entity.clone(),
                    goal: r.get(0)?,
                    quote: r.get(1)?,
                    record: EventId::new(r.get::<_, String>(2)?),
                    said_at: Time(r.get(3)?),
                })
            })?
            .collect()
        })?)
    }
}

/// A card as Markdown.
pub(crate) fn render(card: &Card) -> String {
    let mut md = format!(
        "# {} · card v{}\n\nWritten {}: {}\n\n",
        card.entity,
        card.version,
        day(card.recorded_at),
        cell(&card.reason)
    );
    md.push_str("| Situation | Behaviour | Confidence | Records | First | Last | State |\n");
    md.push_str("|---|---|---|---|---|---|---|\n");
    for r in &card.rows {
        md.push_str(&format!(
            "| {} | {} | {:.2} | {} for, {} against | {} | {} | {} |\n",
            cell(&r.situation),
            cell(&r.behaviour),
            r.confidence,
            r.count,
            r.against,
            day(r.first),
            day(r.last),
            state_name(r.state)
        ));
    }
    if !card.goals.is_empty() {
        md.push_str("\n## Goals\n\n");
        for g in &card.goals {
            md.push_str(&format!(
                "- {}: “{}” ({}, record {})\n",
                cell(&g.goal),
                cell(&g.quote),
                day(g.said_at),
                g.record
            ));
        }
    }
    md
}
