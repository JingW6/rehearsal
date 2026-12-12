//! Set-ups and their activations (Builds 1 and 4). A change of model or prompt set, a
//! rollback included, is a new activation: every gate closes at once, because a pass
//! counts only under the activation in effect, and a fresh test is queued for each person
//! tested first. Pending tests of earlier activations are superseded: one waits per
//! person, for the latest.

use kernel::nouns::Time;
use store::rusqlite::{self, OptionalExtension, Transaction, params};

use super::{Activation, Fidelity, Setup, Waiting};
use crate::Result;
use crate::util::to_json;

impl Fidelity<'_> {
    /// Record the set-up behavioural predictions are made with now. If it is not the one
    /// in effect, it takes effect as a new activation, even if it was in effect before.
    pub fn observe(&self, setup: &Setup, now: Time) -> Result<Activation> {
        Ok(self.db.write_sql(|tx| {
            if let Some(a) = latest(tx)?
                && a.setup == *setup
            {
                return Ok(a);
            }
            let n: i64 = tx.query_row(
                "SELECT coalesce(max(n), 0) + 1 FROM fidelity_activations",
                [],
                |r| r.get(0),
            )?;
            tx.execute(
                "INSERT INTO fidelity_activations (n, model, prompts, at) VALUES (?1, ?2, ?3, ?4)",
                params![n, setup.model, setup.prompts, now.0],
            )?;
            tx.execute(
                "UPDATE fidelity_jobs SET state = 'superseded', closed_at = ?1
                 WHERE state = 'pending'",
                [now.0],
            )?;
            tx.execute(
                "INSERT INTO fidelity_jobs (person, activation, state, waiting, queued_at)
                 SELECT person, ?1, 'pending', ?2, ?3 FROM fidelity_people
                 WHERE rank IS NOT NULL",
                params![n, to_json(&Waiting::Queued { activation: n }), now.0],
            )?;
            Ok(Activation {
                n,
                setup: setup.clone(),
                at: now,
            })
        })?)
    }

    /// The activation in effect: the latest.
    pub fn current(&self) -> Result<Option<Activation>> {
        Ok(self.db.read_sql(latest)?)
    }

    /// Every activation, oldest first.
    pub fn activations(&self) -> Result<Vec<Activation>> {
        Ok(self.db.read_sql(|c| {
            let mut q =
                c.prepare("SELECT n, model, prompts, at FROM fidelity_activations ORDER BY n")?;
            let rows = q.query_map([], activation_row)?;
            rows.collect()
        })?)
    }
}

fn activation_row(r: &rusqlite::Row) -> rusqlite::Result<Activation> {
    Ok(Activation {
        n: r.get(0)?,
        setup: Setup {
            model: r.get(1)?,
            prompts: r.get(2)?,
        },
        at: Time(r.get(3)?),
    })
}

/// The activation in effect.
pub(super) fn latest(c: &rusqlite::Connection) -> rusqlite::Result<Option<Activation>> {
    c.query_row(
        "SELECT n, model, prompts, at FROM fidelity_activations ORDER BY n DESC LIMIT 1",
        [],
        activation_row,
    )
    .optional()
}

/// The number of the activation in effect, inside a transaction.
pub(super) fn latest_n(tx: &Transaction) -> rusqlite::Result<Option<i64>> {
    tx.query_row("SELECT max(n) FROM fidelity_activations", [], |r| r.get(0))
}
