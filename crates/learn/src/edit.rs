//! The card-edit gate (Build 5; design §08 "Card edit", "Card edit gate"; §07 "Replay
//! before keeping", "Roll back on lost skill"). Memory's consolidation proposes small
//! edits to a person's card, one row each; this is where one is kept or not.
//!
//! - One edit at a time per person, and only one made to the card version that is live.
//!   A newer proposal for the same row supersedes an older one; an edit to a card that
//!   has changed since is stale.
//! - The gate: the card with the edit and the card without it are replayed on a
//!   held-out 30% of the person's settled forecasts, chosen by a digest of the proposal,
//!   never among the forecasts that prompted the edit: those whose outcomes moved the
//!   belief the edit is about, or that cited it. The edit is applied, as a new card
//!   version written through memory, only if its mean score is strictly better.
//! - The watch: over the next 20 forecasts about the person settled after it was applied,
//!   the edited card is replayed beside the card it replaced. If it does worse, the card
//!   is rolled back: the exact rows of the previous version are written as the next
//!   version. Otherwise it is kept.
//! - A rolled-back edit is remembered with the evidence its belief stood on then. The
//!   same edit to the same row is not tried again until the belief has 3 new records:
//!   `[Revise]`'s `AppliedOncePerEvidence`.
//!
//! Replaying a card is the persona's work (package 3.3): this module asks a
//! [`CardReplay`].

use std::collections::{BTreeMap, BTreeSet};

use kernel::ledger::{Forecast, digest};
use kernel::nouns::{BeliefId, EntityId, ForecastId, Time};
use kernel::questions::Distribution;
use memory::{CardRow, Edit, Memory, Proposal};
use scoring::ledger::Ledger;
use store::rusqlite::{OptionalExtension, params};

use crate::util::{Found, found, from_json, mean, score_of, to_json};
use crate::{Learn, LearnError, Result};

/// What a forecast would have said with a card holding these rows.
pub trait CardReplay {
    fn replay(
        &self,
        rows: &[CardRow],
        forecast: &Forecast,
    ) -> std::result::Result<Distribution, String>;
}

/// What the gate did with a proposal.
#[derive(Clone, Debug, PartialEq)]
pub enum Reviewed {
    Applied {
        proposal: String,
        version: u32,
        /// Mean scores on the held-out forecasts, lower is better.
        base: f64,
        edited: f64,
        held_out: usize,
    },
    Rejected {
        proposal: String,
        why: String,
    },
    /// Not decided now; it may be later.
    Waiting {
        proposal: String,
        why: String,
    },
}

/// What the watch did with the edit applied last.
#[derive(Clone, Debug, PartialEq)]
pub enum Watched {
    Kept {
        proposal: String,
        base: f64,
        edited: f64,
    },
    RolledBack {
        proposal: String,
        restored: u32,
        base: f64,
        edited: f64,
    },
    Waiting {
        proposal: String,
        settled: usize,
    },
}

/// One decided proposal.
#[derive(Clone, Debug, PartialEq)]
pub struct EditRecord {
    pub proposal: String,
    pub entity: EntityId,
    pub belief: BeliefId,
    pub kind: String,
    pub base: u32,
    /// Applied, kept, rolled back, rejected, stale or superseded.
    pub state: String,
    /// The card version it wrote, and the version that restored the card.
    pub version: Option<u32>,
    pub restored: Option<u32>,
    /// The records its belief stood on when it was decided.
    pub evidence: Vec<String>,
    /// The forecasts it was replayed on.
    pub held_out: Vec<ForecastId>,
    pub why: String,
    pub at: Time,
}

fn kind_of(edit: &Edit) -> (&BeliefId, &'static str) {
    match edit {
        Edit::Add(row) => (&row.belief, "add"),
        Edit::Remove { belief } => (belief, "remove"),
        Edit::Change { belief, .. } => (belief, "change"),
    }
}

/// The rows with the edit made, or `None` when it does not fit them.
fn edited(rows: &[CardRow], edit: &Edit) -> Option<Vec<CardRow>> {
    let has = |b: &BeliefId| rows.iter().any(|r| r.belief == *b);
    match edit {
        Edit::Add(row) if !has(&row.belief) => {
            let mut out = rows.to_vec();
            out.push(row.clone());
            Some(out)
        }
        Edit::Remove { belief } if has(belief) => Some(
            rows.iter()
                .filter(|r| r.belief != *belief)
                .cloned()
                .collect(),
        ),
        Edit::Change { belief, to } if has(belief) && to.belief == *belief => Some(
            rows.iter()
                .map(|r| {
                    if r.belief == *belief {
                        to.clone()
                    } else {
                        r.clone()
                    }
                })
                .collect(),
        ),
        _ => None,
    }
}

/// The forecasts about `entity` settled by `now`, in the order their outcome was known.
fn settled_about<'l>(ledger: &'l Ledger, entity: &EntityId, now: Time) -> Vec<Found<'l>> {
    let mut out: Vec<Found> = found(ledger, now)
        .into_iter()
        .filter(|f| f.forecast.question.subject == *entity)
        .collect();
    out.sort_by(|a, b| (a.known, &a.forecast.id).cmp(&(b.known, &b.forecast.id)));
    out
}

/// The mean score of replaying `rows` on each forecast.
fn replayed(replay: &dyn CardReplay, rows: &[CardRow], on: &[&Found]) -> Result<f64> {
    let mut scores = Vec::new();
    for f in on {
        let d = replay
            .replay(rows, f.forecast)
            .map_err(|e| LearnError::Model(format!("replaying {}: {e}", f.forecast.id)))?;
        scores.push(score_of(&d, f.value)?);
    }
    Ok(mean(&scores))
}

type EditRow = (
    String,
    String,
    String,
    String,
    u32,
    String,
    Option<u32>,
    Option<u32>,
    String,
    String,
    String,
    i64,
);

impl Learn<'_> {
    /// The records a belief stands on: those whose steps moved it, in every version.
    fn evidence(&self, memory: &Memory, belief: &BeliefId) -> Result<BTreeSet<String>> {
        Ok(memory
            .versions(belief)?
            .iter()
            .flat_map(|v| v.evidence.iter().map(|e| e.to_string()))
            .collect())
    }

    /// The forecasts that prompted an edit to a belief's row: those whose outcomes were
    /// weighed on the belief, and those that cited it. Memory keeps both; it has no call
    /// that lists them, so they are read from its tables.
    fn prompting(&self, belief: &BeliefId) -> Result<BTreeSet<String>> {
        Ok(self.db.read_sql(|c| {
            let mut q = c.prepare(
                "SELECT forecast FROM memory_outcomes WHERE belief = ?1
                 UNION SELECT forecast FROM memory_citations WHERE belief = ?1",
            )?;
            q.query_map([belief.as_str()], |r| r.get::<_, String>(0))?
                .collect()
        })?)
    }

    /// The evidence a rolled-back edit to this row was remembered with, last time.
    fn memo(
        &self,
        entity: &EntityId,
        belief: &BeliefId,
        kind: &str,
    ) -> Result<Option<BTreeSet<String>>> {
        let row: Option<String> = self.db.read_sql(|c| {
            c.query_row(
                "SELECT evidence FROM learn_memo WHERE entity = ?1 AND belief = ?2 AND kind = ?3
                 ORDER BY at DESC, rowid DESC LIMIT 1",
                params![entity.as_str(), belief.as_str(), kind],
                |r| r.get(0),
            )
            .optional()
        })?;
        row.map(|e| from_json(&e, "a memo's evidence")).transpose()
    }

    #[allow(clippy::too_many_arguments)]
    fn decide(
        &self,
        p: &Proposal,
        state: &str,
        version: Option<u32>,
        evidence: &BTreeSet<String>,
        held_out: &[ForecastId],
        scores: Option<(f64, f64)>,
        why: &str,
        now: Time,
    ) -> Result<()> {
        let (belief, kind) = kind_of(&p.edit);
        self.db.write_sql(|tx| {
            tx.execute(
                "INSERT INTO learn_edits
                 (proposal, entity, belief, kind, base, state, version, evidence, held_out,
                  base_score, edit_score, why, at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)",
                params![
                    p.id,
                    p.entity.as_str(),
                    belief.as_str(),
                    kind,
                    p.base,
                    state,
                    version,
                    to_json(evidence),
                    to_json(&held_out.iter().map(ForecastId::as_str).collect::<Vec<_>>()),
                    scores.map(|s| s.0),
                    scores.map(|s| s.1),
                    why,
                    now.0
                ],
            )
        })?;
        Ok(())
    }

    /// Every decided edit for a person, oldest first.
    pub fn edits(&self, entity: &EntityId) -> Result<Vec<EditRecord>> {
        let rows: Vec<EditRow> = self.db.read_sql(|c| {
            let mut q = c.prepare(
                "SELECT proposal, entity, belief, kind, base, state, version, restored,
                        evidence, held_out, why, at
                 FROM learn_edits WHERE entity = ?1 ORDER BY at, rowid",
            )?;
            q.query_map([entity.as_str()], |r| {
                Ok((
                    r.get(0)?,
                    r.get(1)?,
                    r.get(2)?,
                    r.get(3)?,
                    r.get(4)?,
                    r.get(5)?,
                    r.get(6)?,
                    r.get(7)?,
                    r.get(8)?,
                    r.get(9)?,
                    r.get(10)?,
                    r.get(11)?,
                ))
            })?
            .collect()
        })?;
        rows.into_iter()
            .map(|r| {
                let held: Vec<String> = from_json(&r.9, "held-out forecasts")?;
                Ok(EditRecord {
                    proposal: r.0,
                    entity: EntityId::new(r.1),
                    belief: BeliefId::new(r.2),
                    kind: r.3,
                    base: r.4,
                    state: r.5,
                    version: r.6,
                    restored: r.7,
                    evidence: from_json(&r.8, "evidence")?,
                    held_out: held.into_iter().map(ForecastId::new).collect(),
                    why: r.10,
                    at: Time(r.11),
                })
            })
            .collect()
    }

    /// Review the edits memory proposed for a person's card: at most one is replayed and
    /// applied or rejected; the rest wait, or are stale or superseded.
    pub fn review(
        &self,
        ledger: &Ledger,
        entity: &EntityId,
        replay: &dyn CardReplay,
        now: Time,
    ) -> Result<Vec<Reviewed>> {
        let memory = self.memory()?;
        let decided: BTreeSet<String> = self
            .edits(entity)?
            .into_iter()
            .map(|e| e.proposal)
            .collect();
        let watching = self
            .edits(entity)?
            .into_iter()
            .find(|e| e.state == "applied");
        let live = memory.card(entity, now)?;
        let live_version = live.as_ref().map_or(0, |c| c.version);
        let live_rows = live.map(|c| c.rows).unwrap_or_default();
        let open: Vec<Proposal> = memory
            .proposals(entity)?
            .into_iter()
            .filter(|p| !decided.contains(&p.id) && p.recorded_at <= now)
            .collect();
        let none = BTreeSet::new();
        let mut out = Vec::new();

        // An edit to a card version that is no longer live is stale; of two edits to the
        // same row of the live version, the newer supersedes the older.
        let mut newest: BTreeMap<(BeliefId, &'static str), &Proposal> = BTreeMap::new();
        for p in &open {
            if p.base != live_version {
                let why = format!("made to card version {}; {live_version} is live", p.base);
                self.decide(p, "stale", None, &none, &[], None, &why, now)?;
                out.push(Reviewed::Rejected {
                    proposal: p.id.clone(),
                    why,
                });
                continue;
            }
            let (belief, kind) = kind_of(&p.edit);
            if let Some(older) = newest.insert((belief.clone(), kind), p) {
                let why = format!("superseded by proposal {}", p.id);
                self.decide(older, "superseded", None, &none, &[], None, &why, now)?;
                out.push(Reviewed::Rejected {
                    proposal: older.id.clone(),
                    why,
                });
            }
        }
        let mut current: Vec<&Proposal> = newest.into_values().collect();
        current.sort_by(|a, b| (a.recorded_at, &a.id).cmp(&(b.recorded_at, &b.id)));
        let Some((p, rest)) = current.split_first() else {
            return Ok(out);
        };
        if let Some(w) = watching {
            for q in std::iter::once(p).chain(rest) {
                out.push(Reviewed::Waiting {
                    proposal: q.id.clone(),
                    why: format!("edit {} is being watched", w.proposal),
                });
            }
            return Ok(out);
        }
        for q in rest {
            out.push(Reviewed::Waiting {
                proposal: q.id.clone(),
                why: "one edit at a time".into(),
            });
        }

        let (belief, kind) = kind_of(&p.edit);
        let evidence = self.evidence(&memory, belief)?;
        if !self.wording.no_memo
            && let Some(memo) = self.memo(entity, belief, kind)?
        {
            let new = evidence.difference(&memo).count();
            if new < self.rules.new_records {
                out.push(Reviewed::Waiting {
                    proposal: p.id.clone(),
                    why: format!(
                        "an edit to this row was rolled back on this evidence: it needs {} new \
                         records, and has {new}",
                        self.rules.new_records
                    ),
                });
                return Ok(out);
            }
        }
        let Some(rows) = edited(&live_rows, &p.edit) else {
            let why = "the edit does not fit the live card".to_owned();
            self.decide(p, "rejected", None, &evidence, &[], None, &why, now)?;
            out.push(Reviewed::Rejected {
                proposal: p.id.clone(),
                why,
            });
            return Ok(out);
        };

        // The held-out 30%: chosen by the proposal, never a forecast that prompted it.
        let prompted = self.prompting(belief)?;
        let settled = settled_about(ledger, entity, now);
        let share = (settled.len() as f64 * self.rules.held_out).ceil() as usize;
        let mut held: Vec<&Found> = settled
            .iter()
            .filter(|f| !prompted.contains(f.forecast.id.as_str()))
            .collect();
        held.sort_by_cached_key(|f| digest(&(p.id.as_str(), f.forecast.id.as_str())));
        held.truncate(share);
        if held.is_empty() {
            out.push(Reviewed::Waiting {
                proposal: p.id.clone(),
                why: "no settled forecast to replay it on".into(),
            });
            return Ok(out);
        }
        let held_ids: Vec<ForecastId> = held.iter().map(|f| f.forecast.id.clone()).collect();
        let base = replayed(replay, &live_rows, &held)?;
        let with = replayed(replay, &rows, &held)?;
        if with < base - 1e-12 {
            let written = memory.write_card(
                entity,
                rows,
                &format!("edit {}: {}", &p.id[..12.min(p.id.len())], p.reason),
                now,
            )?;
            let why = format!(
                "scored {with:.3} against {base:.3} on {} held-out forecasts",
                held.len()
            );
            self.decide(
                p,
                "applied",
                Some(written.version),
                &evidence,
                &held_ids,
                Some((base, with)),
                &why,
                now,
            )?;
            out.push(Reviewed::Applied {
                proposal: p.id.clone(),
                version: written.version,
                base,
                edited: with,
                held_out: held.len(),
            });
        } else {
            let why = format!(
                "no gain: {with:.3} against {base:.3} on {} held-out forecasts",
                held.len()
            );
            self.decide(
                p,
                "rejected",
                None,
                &evidence,
                &held_ids,
                Some((base, with)),
                &why,
                now,
            )?;
            out.push(Reviewed::Rejected {
                proposal: p.id.clone(),
                why,
            });
        }
        Ok(out)
    }

    /// Watch the edit applied last to a person's card: once enough forecasts about them
    /// have settled since, keep it, or roll the card back to the version before it.
    pub fn watch(
        &self,
        ledger: &Ledger,
        entity: &EntityId,
        replay: &dyn CardReplay,
        now: Time,
    ) -> Result<Option<Watched>> {
        let Some(rec) = self
            .edits(entity)?
            .into_iter()
            .find(|e| e.state == "applied")
        else {
            return Ok(None);
        };
        let memory = self.memory()?;
        let cards = memory.cards(entity)?;
        let rows_of = |v: u32| {
            cards
                .iter()
                .find(|c| c.version == v)
                .map(|c| c.rows.clone())
                .unwrap_or_default()
        };
        let base_rows = rows_of(rec.base);
        let edit_rows = rows_of(rec.version.unwrap_or_default());
        let after: Vec<Found> = settled_about(ledger, entity, now)
            .into_iter()
            .filter(|f| f.known > rec.at)
            .collect();
        let n = self.rules.watch;
        if after.len() < n {
            return Ok(Some(Watched::Waiting {
                proposal: rec.proposal,
                settled: after.len(),
            }));
        }
        let next: Vec<&Found> = after[..n].iter().collect();
        let watched: Vec<&str> = next.iter().map(|f| f.forecast.id.as_str()).collect();
        let base = replayed(replay, &base_rows, &next)?;
        let with = replayed(replay, &edit_rows, &next)?;
        if with > base + 1e-12 {
            let restored = memory
                .write_card(
                    entity,
                    base_rows,
                    &format!(
                        "rolled back edit {}: worse over the next {n} settled",
                        &rec.proposal[..12.min(rec.proposal.len())]
                    ),
                    now,
                )?
                .version;
            let evidence = self.evidence(&memory, &rec.belief)?;
            self.db.write_sql(|tx| {
                tx.execute(
                    "UPDATE learn_edits SET state = 'rolled_back', restored = ?2, watched = ?3,
                            watch_base = ?4, watch_edit = ?5, closed_at = ?6
                     WHERE proposal = ?1",
                    params![rec.proposal, restored, to_json(&watched), base, with, now.0],
                )?;
                tx.execute(
                    "INSERT INTO learn_memo (proposal, entity, belief, kind, evidence, at)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                    params![
                        rec.proposal,
                        entity.as_str(),
                        rec.belief.as_str(),
                        rec.kind,
                        to_json(&evidence),
                        now.0
                    ],
                )
            })?;
            Ok(Some(Watched::RolledBack {
                proposal: rec.proposal,
                restored,
                base,
                edited: with,
            }))
        } else {
            self.db.write_sql(|tx| {
                tx.execute(
                    "UPDATE learn_edits SET state = 'kept', watched = ?2, watch_base = ?3,
                            watch_edit = ?4, closed_at = ?5
                     WHERE proposal = ?1",
                    params![rec.proposal, to_json(&watched), base, with, now.0],
                )
            })?;
            Ok(Some(Watched::Kept {
                proposal: rec.proposal,
                base,
                edited: with,
            }))
        }
    }
}
