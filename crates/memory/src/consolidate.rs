//! Consolidation and rebuild (Builds 9, 10, 15; design §07 "Consolidation"): in the
//! background, never per message. It is due nightly, when the importance of the episodes
//! stored since the last run passes a threshold, or after a large miss. A run expires
//! candidates whose time is up and proposes small delta edits to each card, one row at a
//! time, each with its reason. Proposals are stored, not applied: applying them is
//! package 3.2's gate.
//!
//! Rebuild and compare, monthly and on request: the card is rebuilt from the evidence and
//! the step log alone (each standing step recomputed from its outcome) and compared with
//! the live card. Large differences are flagged; nothing is applied.

use kernel::nouns::{BeliefId, BeliefState, EntityId, Time};
use serde::{Deserialize, Serialize};
use store::rusqlite::{OptionalExtension, params};

use crate::belief::{BeliefOrigin, Filter, Held};
use crate::card::CardRow;
use crate::checkable::unsaveable;
use crate::{Memory, MemoryError, Result};

const CONSOLIDATED_AT: &str = "consolidated_at";

/// Why consolidation is due.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Trigger {
    /// A night has passed since the last run.
    Nightly,
    /// The importance of the episodes stored since the last run.
    Importance(f64),
    /// A step since the last run missed by a large error.
    LargeMiss,
}

/// What a consolidation run did.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Consolidated {
    pub expired: usize,
    pub proposed: usize,
}

/// A small delta edit to a card: one row.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Edit {
    Add(CardRow),
    Remove { belief: BeliefId },
    Change { belief: BeliefId, to: CardRow },
}

/// A proposed edit to the card version `base`, with its reason. Never applied here.
#[derive(Clone, Debug, PartialEq)]
pub struct Proposal {
    pub id: String,
    pub entity: EntityId,
    /// The card version it edits; 0 when the person has no card yet.
    pub base: u32,
    pub edit: Edit,
    pub reason: String,
    pub recorded_at: Time,
}

/// A card rebuilt from its beliefs, and how it differs from the live one.
#[derive(Clone, Debug, PartialEq)]
pub struct Rebuilt {
    pub entity: EntityId,
    pub live_version: Option<u32>,
    pub rows: Vec<CardRow>,
    pub differences: Vec<String>,
    pub flagged: bool,
}

/// A live card that differs from its rebuild.
#[derive(Clone, Debug, PartialEq)]
pub struct Flag {
    pub entity: EntityId,
    pub live_version: Option<u32>,
    pub differences: Vec<String>,
    pub recorded_at: Time,
}

fn named(r: &CardRow) -> String {
    format!("row “When {}, then {}”", r.situation, r.behaviour)
}

fn state_name(state: BeliefState) -> &'static str {
    match state {
        BeliefState::Candidate => "candidate",
        BeliefState::Active => "active",
        BeliefState::Closed => "closed",
    }
}

impl Memory<'_> {
    fn last_run(&self) -> Result<Option<Time>> {
        Ok(self
            .db
            .read_sql(|c| {
                c.query_row(
                    "SELECT value FROM memory_state WHERE key = ?1",
                    [CONSOLIDATED_AT],
                    |r| r.get(0),
                )
                .optional()
            })?
            .map(Time))
    }

    /// Whether consolidation is due at `now`, and why.
    pub fn due(&self, now: Time) -> Result<Option<Trigger>> {
        let Some(last) = self.last_run()? else {
            return Ok(Some(Trigger::Nightly));
        };
        let misses: Vec<(String, String)> = self.db.read_sql(|c| {
            let mut q = c.prepare(
                "SELECT belief, evidence FROM memory_steps
                 WHERE kind = 'step' AND recorded_at > ?1 AND recorded_at <= ?2
                 AND abs(observed - stated) >= ?3",
            )?;
            q.query_map(params![last.0, now.0, self.rules.large_miss - 1e-9], |r| {
                Ok((r.get(0)?, r.get(1)?))
            })?
            .collect()
        })?;
        for (belief, evidence) in misses {
            let committed = self
                .held(&BeliefId::new(belief), now)?
                .is_some_and(|h| h.steps.iter().any(|s| s.evidence == evidence));
            if committed {
                return Ok(Some(Trigger::LargeMiss));
            }
        }
        let importance: f64 = self.db.read_sql(|c| {
            c.query_row(
                "SELECT coalesce(sum(importance), 0.0) FROM memory_episodes
                 WHERE recorded_at > ?1 AND recorded_at <= ?2",
                params![last.0, now.0],
                |r| r.get(0),
            )
        })?;
        if importance >= self.rules.importance - 1e-9 {
            return Ok(Some(Trigger::Importance(importance)));
        }
        if now >= last.plus(self.rules.night) {
            return Ok(Some(Trigger::Nightly));
        }
        Ok(None)
    }

    /// Run consolidation: expire candidates, propose small edits to each card.
    pub fn consolidate(&self, now: Time) -> Result<Consolidated> {
        let w = self.lock();
        let _g = w.hold();
        let expired = self.expire_held(now)?.len();
        let mut proposed = 0;
        for entity in self.people()? {
            proposed += self.propose_edits(&entity, now)?;
        }
        self.db.write_sql(|tx| {
            tx.execute(
                "INSERT INTO memory_state (key, value) VALUES (?1, ?2)
                 ON CONFLICT (key) DO UPDATE SET value = excluded.value",
                params![CONSOLIDATED_AT, now.0],
            )
        })?;
        Ok(Consolidated { expired, proposed })
    }

    /// Propose one edit per row that differs between the live card and the beliefs held.
    fn propose_edits(&self, entity: &EntityId, now: Time) -> Result<usize> {
        let live = self.card(entity, now)?;
        let base = live.as_ref().map_or(0, |c| c.version);
        let on_card = live.map(|c| c.rows).unwrap_or_default();
        let held = self.load(Filter::About(entity), now)?;
        let rows: Vec<CardRow> = held
            .iter()
            .filter(|h| h.current().state != BeliefState::Closed)
            .map(|h| self.row_from(h))
            .collect();
        let mut edits: Vec<(Edit, String)> = Vec::new();
        for r in &rows {
            match on_card.iter().find(|c| c.belief == r.belief) {
                None => {
                    if unsaveable(&r.situation, &r.behaviour, r.count, r.first, r.last).is_some()
                        || self
                            .fits_anyone(entity, &r.situation, &r.behaviour)?
                            .is_some()
                    {
                        continue;
                    }
                    edits.push((
                        Edit::Add(r.clone()),
                        format!(
                            "{} belief not on the card: {} for, {} against, confidence {:.2}",
                            state_name(r.state),
                            r.count,
                            r.against,
                            r.confidence
                        ),
                    ));
                }
                Some(c) if c.state != r.state => edits.push((
                    Edit::Change {
                        belief: r.belief.clone(),
                        to: r.clone(),
                    },
                    format!(
                        "{} on the card, {} now",
                        state_name(c.state),
                        state_name(r.state)
                    ),
                )),
                Some(c) if (c.confidence - r.confidence).abs() >= 0.05 - 1e-9 => edits.push((
                    Edit::Change {
                        belief: r.belief.clone(),
                        to: r.clone(),
                    },
                    format!(
                        "confidence {:.2} on the card, {:.2} now",
                        c.confidence, r.confidence
                    ),
                )),
                Some(_) => {}
            }
        }
        for c in &on_card {
            if rows.iter().any(|r| r.belief == c.belief) {
                continue;
            }
            let why = held
                .iter()
                .find(|h| *h.id() == c.belief)
                .and_then(|h| self.view(h).closed_because)
                .map_or_else(
                    || "no longer held".to_owned(),
                    |why| format!("closed: {why}"),
                );
            edits.push((
                Edit::Remove {
                    belief: c.belief.clone(),
                },
                why,
            ));
        }
        let mut proposed = 0;
        self.db.write_sql(|tx| {
            for (edit, reason) in &edits {
                let json = serde_json::to_string(edit).expect("an edit serializes");
                let id = kernel::ledger::digest(&(entity.as_str(), base, &json));
                proposed += tx.execute(
                    "INSERT OR IGNORE INTO memory_proposals (id, entity, base, edit, reason, recorded_at)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                    params![id, entity.as_str(), base, json, reason, now.0],
                )?;
            }
            Ok(())
        })?;
        Ok(proposed)
    }

    /// The edits proposed for a person's card, oldest first.
    pub fn proposals(&self, entity: &EntityId) -> Result<Vec<Proposal>> {
        let rows: Vec<(String, u32, String, String, i64)> = self.db.read_sql(|c| {
            let mut q = c.prepare(
                "SELECT id, base, edit, reason, recorded_at FROM memory_proposals
                 WHERE entity = ?1 ORDER BY recorded_at, id",
            )?;
            q.query_map([entity.as_str()], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))
            })?
            .collect()
        })?;
        rows.into_iter()
            .map(|(id, base, edit, reason, at)| {
                Ok(Proposal {
                    edit: serde_json::from_str(&edit)
                        .map_err(|e| MemoryError::Store(format!("proposal {id}: {e}")))?,
                    id,
                    entity: entity.clone(),
                    base,
                    reason,
                    recorded_at: Time(at),
                })
            })
            .collect()
    }

    /// A belief rebuilt from its evidence and step log: each standing step recomputed
    /// from its outcome, and the state from the rules. None when it rebuilds closed.
    fn rebuild_row(&self, h: &Held) -> Option<CardRow> {
        let mut confidence = match h.origin {
            BeliefOrigin::Inferred => self.rules.inferred_at,
            BeliefOrigin::Stated => self.rules.stated_at,
        };
        let standing = h.standing();
        for s in &standing {
            let step = match (s.observed, s.stated) {
                (Some(o), Some(p)) => {
                    (self.rules.step * (o - p)).clamp(-self.rules.step, self.rules.step)
                }
                _ => s.delta,
            };
            confidence = (confidence + step).clamp(0.0, 1.0);
        }
        // Closed without a step: contradicted, expired, or closed by a later record.
        let closed_outright = h
            .versions
            .iter()
            .find(|v| v.state == BeliefState::Closed)
            .is_some_and(|v| v.evidence.is_empty());
        let closed_by_score =
            confidence < self.rules.close_under - 1e-9 && standing.len() >= self.rules.close_after;
        if closed_outright || closed_by_score {
            return None;
        }
        let state = match h.origin {
            BeliefOrigin::Stated => BeliefState::Active,
            BeliefOrigin::Inferred => {
                let records: Vec<(String, String, Time)> = standing
                    .iter()
                    .map(|s| (s.record.to_string(), s.thread.clone(), s.at))
                    .collect();
                if self.activates(&records) {
                    BeliefState::Active
                } else {
                    BeliefState::Candidate
                }
            }
        };
        Some(CardRow {
            confidence,
            state,
            ..self.row_from(h)
        })
    }

    /// Rebuild a person's card from their beliefs and compare it with the live card.
    /// A card that differs is flagged; the live card is not changed.
    pub fn rebuild(&self, entity: &EntityId, now: Time) -> Result<Rebuilt> {
        let w = self.lock();
        let _g = w.hold();
        let live = self.card(entity, now)?;
        let rows: Vec<CardRow> = self
            .load(Filter::About(entity), now)?
            .iter()
            .filter_map(|h| self.rebuild_row(h))
            .collect();
        let mut differences = Vec::new();
        if let Some(card) = &live {
            for c in &card.rows {
                match rows.iter().find(|r| r.belief == c.belief) {
                    None => differences.push(format!("{}: on the card, not rebuilt", named(c))),
                    Some(r) => {
                        if c.state != r.state {
                            differences.push(format!(
                                "{}: {} on the card, {} rebuilt",
                                named(c),
                                state_name(c.state),
                                state_name(r.state)
                            ));
                        }
                        if (c.confidence - r.confidence).abs() >= self.rules.rebuild_gap - 1e-9 {
                            differences.push(format!(
                                "{}: confidence {:.2} on the card, {:.2} rebuilt",
                                named(c),
                                c.confidence,
                                r.confidence
                            ));
                        }
                    }
                }
            }
            for r in rows
                .iter()
                .filter(|r| !card.rows.iter().any(|c| c.belief == r.belief))
            {
                differences.push(format!("{}: rebuilt, not on the card", named(r)));
            }
        }
        let live_version = live.map(|c| c.version);
        let flagged = !differences.is_empty();
        if flagged {
            let d = serde_json::to_string(&differences).expect("strings serialize");
            let rebuilt = serde_json::to_string(&rows).expect("rows serialize");
            self.db.write_sql(|tx| {
                tx.execute(
                    "INSERT INTO memory_flags (entity, live_version, differences, rebuilt, recorded_at)
                     VALUES (?1, ?2, ?3, ?4, ?5)",
                    params![entity.as_str(), live_version, d, rebuilt, now.0],
                )
            })?;
        }
        Ok(Rebuilt {
            entity: entity.clone(),
            live_version,
            rows,
            differences,
            flagged,
        })
    }

    /// The flags raised on a person's card, oldest first.
    pub fn flags(&self, entity: &EntityId) -> Result<Vec<Flag>> {
        let rows: Vec<(Option<u32>, String, i64)> = self.db.read_sql(|c| {
            let mut q = c.prepare(
                "SELECT live_version, differences, recorded_at FROM memory_flags
                 WHERE entity = ?1 ORDER BY recorded_at, rowid",
            )?;
            q.query_map([entity.as_str()], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
                .collect()
        })?;
        Ok(rows
            .into_iter()
            .map(|(live_version, d, at)| Flag {
                entity: entity.clone(),
                live_version,
                differences: serde_json::from_str(&d).unwrap_or_default(),
                recorded_at: Time(at),
            })
            .collect())
    }

    /// The people with a card.
    pub(crate) fn carded(&self) -> Result<Vec<EntityId>> {
        let ids: Vec<String> = self.db.read_sql(|c| {
            let mut q = c.prepare("SELECT DISTINCT entity FROM memory_cards ORDER BY entity")?;
            q.query_map([], |r| r.get(0))?.collect()
        })?;
        Ok(ids.into_iter().map(EntityId::new).collect())
    }
}
