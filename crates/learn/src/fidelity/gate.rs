//! The one function that decides whether behavioural predictions about a person may be
//! shown (Builds 4 and 5). Every screen, command and tool asks [`Fidelity::decide`]
//! before sampling, and [`Fidelity::release`] again before anything is returned: a
//! cached turn, a fork, a job's output or a direct link included. A closed gate withholds
//! the predictions from the payload itself, so nothing downstream can show them.
//!
//! Open only on a completed pass for the person under the activation in effect, not
//! obsolete, with 300 replies or more. A pass under an earlier activation, even of the
//! same set-up, does not count; nor does a failed, untested, pending or interrupted test.

use kernel::nouns::{EntityId, Time};
use serde::{Deserialize, Serialize};
use store::rusqlite::{OptionalExtension, params};

use super::{Fidelity, MIN_REPLIES, Recorded, Setup, Status, Verdict, Waiting, count};
use crate::Result;
use crate::util::from_json;

/// What the gate decided for a person.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Gate {
    pub person: EntityId,
    /// Behavioural predictions may be shown.
    pub open: bool,
    /// The activation in effect when it was decided.
    pub activation: Option<i64>,
    pub status: Status,
}

impl Gate {
    /// What a sample taken while the gate is open carries, to be released later.
    pub fn pass(&self) -> Option<Pass> {
        match (self.open, self.activation) {
            (true, Some(activation)) => Some(Pass {
                person: self.person.clone(),
                activation,
            }),
            _ => None,
        }
    }

    /// Why it is closed, in a sentence. It names no prediction.
    pub fn why(&self) -> String {
        if self.open {
            return "passed the fidelity test under the set-up in effect".into();
        }
        let s = &self.status;
        if s.activation.is_none() {
            return Waiting::NoSetup.say();
        }
        match (&s.result, s.verdict) {
            (Some(r), Verdict::Failed) => format!(
                "failed the fidelity test under the set-up in effect ({})",
                r.shortfalls.join(", ")
            ),
            (Some(_), Verdict::Passed) => format!(
                "passed under the set-up in effect, with {} of {MIN_REPLIES} replies",
                s.replies
            ),
            _ => match &s.waiting {
                Some(w) => format!("not tested yet under the set-up in effect: {}", w.say()),
                None => "not tested yet under the set-up in effect".into(),
            },
        }
    }
}

/// A sample taken while a person's gate was open: who, and under which activation.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Pass {
    pub person: EntityId,
    pub activation: i64,
}

/// Behavioural predictions about a person, as a payload carries them: shown, or withheld
/// with the reason and nothing else.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(tag = "behavioural", rename_all = "snake_case")]
pub enum Behavioural<T> {
    Shown { activation: i64, predictions: T },
    Withheld { why: String },
}

impl Fidelity<'_> {
    /// What is known of a person under the set-up in effect.
    pub fn status(&self, person: &EntityId) -> Result<Status> {
        let current = self.current()?;
        let history = self.results(person)?;
        let counts: Option<(usize, usize, Option<usize>)> = self.db.read_sql(|c| {
            c.query_row(
                "SELECT messages, replies, rank FROM fidelity_people WHERE person = ?1",
                [person.as_str()],
                |r| {
                    Ok((
                        count(r, 0)?,
                        count(r, 1)?,
                        r.get::<_, Option<i64>>(2)?.map(|n| n as usize),
                    ))
                },
            )
            .optional()
        })?;
        let (messages, replies, rank) = counts.unwrap_or((0, 0, None));

        // Under the activation in effect, the newest completed check decides. A check that
        // did not complete stays in the history, and the person is not tested yet.
        let result: Option<Recorded> = current.as_ref().and_then(|a| {
            history
                .iter()
                .find(|r| {
                    r.activation == a.n
                        && !r.obsolete
                        && matches!(r.verdict, Verdict::Passed | Verdict::Failed)
                })
                .cloned()
        });
        let verdict = result.as_ref().map_or(Verdict::NotTestedYet, |r| r.verdict);

        let waiting = match &current {
            None => Some(Waiting::NoSetup),
            Some(a) => {
                let job: Option<(String, Option<String>, Option<i64>)> = self.db.read_sql(|c| {
                    c.query_row(
                        "SELECT state, waiting, read FROM fidelity_jobs
                             WHERE person = ?1 AND activation = ?2
                               AND state IN ('pending', 'claimed')
                             ORDER BY id DESC LIMIT 1",
                        params![person.as_str(), a.n],
                        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
                    )
                    .optional()
                })?;
                match job {
                    Some((state, _, Some(read))) if state == "claimed" => Some(Waiting::Checking {
                        activation: a.n,
                        read,
                    }),
                    Some((_, Some(w), _)) => Some(from_json(&w, "a pending test's wait")?),
                    Some(_) => Some(Waiting::Queued { activation: a.n }),
                    None if rank.is_none() => Some(Waiting::NotAmongFirst),
                    None => None,
                }
            }
        };
        let next = waiting.as_ref().and_then(Waiting::next);
        Ok(Status {
            person: person.clone(),
            messages,
            replies,
            rank,
            activation: current.map(|a| a.n),
            verdict,
            result,
            waiting,
            next,
            history,
        })
    }

    /// Every person the job last counted, those tested first by rank, then the rest.
    pub fn people(&self) -> Result<Vec<Status>> {
        let people: Vec<String> = self.db.read_sql(|c| {
            let mut q = c.prepare(
                "SELECT person FROM fidelity_people
                 ORDER BY rank IS NULL, rank, messages DESC, person",
            )?;
            let rows = q.query_map([], |r| r.get(0))?;
            rows.collect()
        })?;
        people
            .into_iter()
            .map(|p| self.status(&EntityId::new(p)))
            .collect()
    }

    /// The gate on a person, under the activation in effect.
    pub fn gate(&self, person: &EntityId) -> Result<Gate> {
        let status = self.status(person)?;
        let open = status.activation.is_some()
            && status.verdict == Verdict::Passed
            && status.replies >= MIN_REPLIES
            && status.result.as_ref().is_some_and(|r| {
                !r.obsolete && Some(r.activation) == status.activation && r.replies >= MIN_REPLIES
            });
        Ok(Gate {
            person: person.clone(),
            open,
            activation: status.activation,
            status,
        })
    }

    /// The one decision, for every screen, command and tool. `setup` is the set-up the
    /// caller would sample with, when it has one: a change takes effect here, and closes
    /// every gate at once. With `None` the gate reads the activation in effect.
    pub fn decide(&self, person: &EntityId, setup: Option<&Setup>, now: Time) -> Result<Gate> {
        if let Some(setup) = setup {
            self.observe(setup, now)?;
        }
        self.gate(person)
    }

    /// Sample behavioural predictions about a person only through an open gate, and ask
    /// it again before they are returned. A closed gate samples nothing.
    pub fn sample<T>(
        &self,
        person: &EntityId,
        setup: Option<&Setup>,
        now: Time,
        sample: impl FnOnce(&Pass) -> T,
    ) -> Result<Behavioural<T>> {
        let gate = self.decide(person, setup, now)?;
        let Some(pass) = gate.pass() else {
            return Ok(Behavioural::Withheld { why: gate.why() });
        };
        let predictions = sample(&pass);
        // The set-up the sample was taken with is not observed again: if it has been
        // replaced meanwhile, observing it would put it back in effect.
        self.release(&pass, predictions, None, now)
    }

    /// Return predictions sampled earlier, a cached turn, a fork or a linked one, only if
    /// the gate is open now under the same activation they were sampled under.
    pub fn release<T>(
        &self,
        pass: &Pass,
        predictions: T,
        setup: Option<&Setup>,
        now: Time,
    ) -> Result<Behavioural<T>> {
        let gate = self.decide(&pass.person, setup, now)?;
        if !gate.open {
            return Ok(Behavioural::Withheld { why: gate.why() });
        }
        if gate.activation != Some(pass.activation) {
            return Ok(Behavioural::Withheld {
                why: "sampled under an earlier set-up".into(),
            });
        }
        Ok(Behavioural::Shown {
            activation: pass.activation,
            predictions,
        })
    }
}
