//! One run of the job: who is tested, whether their newest fifth may be read, the claim,
//! the check and its result (Builds 1, 2, 3, 6, 8 and 9).
//!
//! In order: a read left without a result by a restart is closed as interrupted; the set-up
//! in effect is observed; the dates are read and the people tested first ranked; a test
//! is queued for each who still needs a pass; and each queued test is looked at on the
//! dates alone. Those whose newest fifth may be read get their cards, built from records
//! before their cut. Then a run set is started on the job table, and in one transaction
//! each read is claimed, with its time, cut and last message. Only then are the answers
//! loaded, and package 2.3's harness run on the people claimed. What it finds is stored
//! under the activation the reads were claimed for.

use std::collections::{BTreeMap, BTreeSet};

use evals::fidelity::{self as harness, Report, Run, Shortfall};
use evals::split::Split;
use evals::{Refused, fidelity::Verdict as Judged};
use kernel::nouns::{EntityId, Time};
use schedule::{JobTable, Lease, SeedState};
use store::rusqlite::{self, OptionalExtension, params};

use super::setup::latest_n;
use super::{
    COOLDOWN, Card, Case, Dates, Fidelity, Gain, Inputs, MIN_REPLIES, Numbers, READ, Read, Scores,
    Spread, Swap, Ticked, Verdict, WHO_FIRST, Waiting, last_read, read_row,
};
use crate::util::to_json;
use crate::{LearnError, Result};

/// What the job's run sets are about, as the job table shows them.
pub const SUBJECT: &str = "fidelity";

/// One person's counts, from the dates.
struct Count {
    messages: usize,
    replies: usize,
    rank: Option<usize>,
}

/// Each person's messages exchanged with you (the messages you sent, and their replies)
/// and replies; the [`WHO_FIRST`] with most messages ranked, ties by id.
fn counts(dates: &[Dates]) -> BTreeMap<EntityId, Count> {
    let mut by: BTreeMap<EntityId, (usize, usize)> = BTreeMap::new();
    for d in dates {
        let c = by.entry(d.person.clone()).or_default();
        c.0 += 1;
        c.1 += usize::from(d.replied);
    }
    let mut order: Vec<(&EntityId, usize)> = by.iter().map(|(p, (s, r))| (p, s + r)).collect();
    order.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(b.0)));
    let ranks: BTreeMap<EntityId, usize> = order
        .iter()
        .take(WHO_FIRST)
        .enumerate()
        .map(|(i, (p, _))| ((*p).clone(), i + 1))
        .collect();
    by.into_iter()
        .map(|(p, (sent, replies))| {
            let rank = ranks.get(&p).copied();
            (
                p,
                Count {
                    messages: sent + replies,
                    replies,
                    rank,
                },
            )
        })
        .collect()
}

/// A person whose newest fifth may be read, found on the dates alone.
struct Ready<'d> {
    person: EntityId,
    job: i64,
    split: Split<&'d Dates>,
    last_stimulus: Time,
    /// Settled messages the split holds.
    cases: usize,
    card: Option<Card>,
}

impl Ready<'_> {
    /// The messages the split holds: the claim covers these and no others.
    fn ids(&self, dates: &[Dates]) -> BTreeSet<String> {
        dates
            .iter()
            .filter(|d| d.person == self.person)
            .map(|d| d.id.clone())
            .collect()
    }
}

/// A card may be used at this cut: its version and every record it draws on were
/// available before it, as package 2.3 checks.
fn usable(split: &Split<&Dates>, card: &Card) -> bool {
    card.recorded_at < split.check_from() && split.admit(&card.drawn_from).is_ok()
}

fn input(what: &str, e: String) -> LearnError {
    LearnError::Invalid(format!("{what}: {e}"))
}

impl Fidelity<'_> {
    /// One run of the job, at `now`.
    pub fn tick(&self, inputs: &dyn Inputs, now: Time) -> Result<Ticked> {
        self.close_interrupted(now)?;
        let Some(setup) = inputs.setup() else {
            return Ok(Ticked::default());
        };
        let act = self.observe(&setup, now)?;
        let mut ticked = Ticked {
            activation: Some(act.n),
            ..Ticked::default()
        };
        let dates = inputs
            .dates(now)
            .map_err(|e| input("the dates of settled messages", e))?;
        let counts = counts(&dates);
        self.write_counts(&counts, now)?;
        self.queue(act.n, &counts, now)?;

        // On the dates alone: whose newest fifth may be read.
        let eligible = self.eligible(act.n, &counts, &dates, now)?;
        let Some(first) = eligible.iter().min_by_key(|r| r.split.check_from()) else {
            return Ok(ticked);
        };
        // Package 2.3 checks every card in a run, its own or lent to the swap check, at the
        // earliest cut of the batch. So each is built as of that cut, and checked there
        // before anything is claimed: a person whose card cannot be had, or whose card
        // version or records came too late, spends no read.
        let frame = first.split.check_from();
        let mut own = Vec::new();
        for r in &eligible {
            let card = inputs
                .card(&r.person, frame)
                .map_err(|e| input("a card", e))?;
            own.push(card.filter(|c| usable(&first.split, c)));
        }
        // The other people tested first lend their cards to the swap check. None of their
        // answers is loaded.
        let mut swaps: Vec<Card> = Vec::new();
        for (person, c) in &counts {
            if c.rank.is_none() || eligible.iter().any(|r| r.person == *person) {
                continue;
            }
            if let Some(card) = inputs.card(person, frame).map_err(|e| input("a card", e))?
                && usable(&first.split, &card)
            {
                swaps.push(card);
            }
        }
        let mut ready = Vec::new();
        for (r, card) in eligible.into_iter().zip(own) {
            match card {
                Some(card) => ready.push(Ready {
                    card: Some(card),
                    ..r
                }),
                None => self.wait(r.job, &Waiting::NoCard { activation: act.n })?,
            }
        }
        if ready.is_empty() {
            return Ok(ticked);
        }

        // The run set first, its seeds running, so a claim is never without one; then the
        // claim, in one transaction.
        let (batch, job, mut leases) = self.start_batch(act.n, &ready, now)?;
        let claimed = self.claim(act.n, batch, &ready, now)?;
        let table = JobTable::new(self.db);
        let claimed_seeds: BTreeSet<u32> = claimed.iter().map(|r| r.seed).collect();
        for (seed, lease) in leases.iter_mut().enumerate() {
            let seed = seed as u32;
            if !claimed_seeds.contains(&seed) {
                end(&table, &job, seed, lease.take(), false, now)?;
            }
        }
        if claimed.is_empty() {
            self.end_batch(batch, &job, now)?;
            return Ok(ticked);
        }

        // Only now, the answers: the cases of the people claimed, as the dates held them.
        let held: BTreeMap<&EntityId, BTreeSet<String>> = ready
            .iter()
            .filter(|r| claimed.iter().any(|c| c.person == r.person))
            .map(|r| (&r.person, r.ids(&dates)))
            .collect();
        let report = match inputs.cases(now) {
            Ok(all) => {
                let cases: Vec<Case> = all
                    .into_iter()
                    .filter(|c| held.get(&c.person).is_some_and(|ids| ids.contains(&c.id)))
                    .collect();
                check(inputs, &ready, &claimed, swaps, &cases, now)
            }
            Err(e) => Err(Refused::Invalid(format!(
                "the cases could not be read: {e}"
            ))),
        };

        let replies: BTreeMap<&EntityId, usize> =
            counts.iter().map(|(p, c)| (p, c.replies)).collect();
        self.complete(&claimed, &report, &replies, now)?;
        for read in &claimed {
            let found = report.as_ref().ok().and_then(|r| r.get(&read.person));
            let lease = leases[read.seed as usize].take();
            end(&table, &job, read.seed, lease, found.is_some(), now)?;
        }
        self.end_batch(batch, &job, now)?;

        for read in &claimed {
            if let Some(r) = self
                .results(&read.person)?
                .into_iter()
                .find(|r| r.read == read.n)
            {
                ticked.recorded.push(r);
            }
        }
        ticked.claimed = claimed;
        Ok(ticked)
    }

    /// What the job last read of each person.
    fn write_counts(&self, counts: &BTreeMap<EntityId, Count>, now: Time) -> Result<()> {
        Ok(self.db.write_sql(|tx| {
            tx.execute("DELETE FROM fidelity_people", [])?;
            let mut insert = tx.prepare(
                "INSERT INTO fidelity_people (person, messages, replies, rank, at)
                 VALUES (?1, ?2, ?3, ?4, ?5)",
            )?;
            for (p, c) in counts {
                insert.execute(params![
                    p.as_str(),
                    c.messages as i64,
                    c.replies as i64,
                    c.rank.map(|r| r as i64),
                    now.0
                ])?;
            }
            Ok(())
        })?)
    }

    /// Queue a test for each person tested first who still needs a pass under this
    /// activation, unless one waits or runs; a pending test of anyone else is superseded.
    fn queue(&self, activation: i64, counts: &BTreeMap<EntityId, Count>, now: Time) -> Result<()> {
        let first: Vec<&EntityId> = counts
            .iter()
            .filter(|(_, c)| c.rank.is_some())
            .map(|(p, _)| p)
            .collect();
        Ok(self.db.write_sql(|tx| {
            let pending: Vec<(i64, String, i64)> = {
                let mut q = tx.prepare(
                    "SELECT id, person, activation FROM fidelity_jobs WHERE state = 'pending'",
                )?;
                let rows = q.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
                rows.collect::<rusqlite::Result<_>>()?
            };
            for (id, person, act) in pending {
                if act != activation || !first.iter().any(|p| p.as_str() == person) {
                    tx.execute(
                        "UPDATE fidelity_jobs SET state = 'superseded', closed_at = ?2
                         WHERE id = ?1",
                        params![id, now.0],
                    )?;
                }
            }
            for person in first {
                let busy: bool = tx.query_row(
                    "SELECT EXISTS (SELECT 1 FROM fidelity_jobs WHERE person = ?1
                         AND (state = 'pending' OR (state = 'claimed' AND activation = ?2)))
                     OR EXISTS (SELECT 1 FROM fidelity_results WHERE person = ?1
                         AND activation = ?2 AND verdict = 'passed')",
                    params![person.as_str(), activation],
                    |r| r.get(0),
                )?;
                if !busy {
                    tx.execute(
                        "INSERT INTO fidelity_jobs (person, activation, state, waiting, queued_at)
                         VALUES (?1, ?2, 'pending', ?3, ?4)",
                        params![
                            person.as_str(),
                            activation,
                            to_json(&Waiting::Queued { activation }),
                            now.0
                        ],
                    )?;
                }
            }
            Ok(())
        })?)
    }

    /// Look at each pending test of this activation on the dates alone, and say what each
    /// waits for. Returns those whose newest fifth may be read now.
    fn eligible<'d>(
        &self,
        activation: i64,
        counts: &BTreeMap<EntityId, Count>,
        dates: &'d [Dates],
        now: Time,
    ) -> Result<Vec<Ready<'d>>> {
        let jobs: Vec<(i64, String)> = self.db.read_sql(|c| {
            let mut q = c.prepare(
                "SELECT id, person FROM fidelity_jobs
                 WHERE state = 'pending' AND activation = ?1 ORDER BY person",
            )?;
            let rows = q.query_map([activation], |r| Ok((r.get(0)?, r.get(1)?)))?;
            rows.collect()
        })?;
        let mut ready = Vec::new();
        for (job, person) in jobs {
            let person = EntityId::new(person);
            let replies = counts.get(&person).map_or(0, |c| c.replies);
            let more = Waiting::MoreHistory {
                replies,
                need: MIN_REPLIES,
            };
            if replies < MIN_REPLIES {
                self.wait(job, &more)?;
                continue;
            }
            let last = self.last_read(&person)?;
            if let Some(l) = &last
                && now < l.at.plus(COOLDOWN)
            {
                let next = l.at.plus(COOLDOWN);
                self.wait(job, &Waiting::Cooldown { activation, next })?;
                continue;
            }
            let mine: Vec<&Dates> = dates.iter().filter(|d| d.person == person).collect();
            let cases = mine.len();
            let Ok(split) = Split::new(mine) else {
                self.wait(job, &more)?;
                continue;
            };
            if let Some(l) = &last
                && split.check_from() <= l.last_stimulus
            {
                let after = l.last_stimulus;
                self.wait(job, &Waiting::FreshCases { activation, after })?;
                continue;
            }
            let Some(last_stimulus) = split
                .check(None, now)
                .ok()
                .and_then(|s| s.last())
                .map(|d| d.at)
            else {
                self.wait(job, &more)?;
                continue;
            };
            self.wait(job, &Waiting::Queued { activation })?;
            ready.push(Ready {
                person,
                job,
                split,
                last_stimulus,
                cases,
                card: None,
            });
        }
        Ok(ready)
    }

    /// Say what a pending test waits for.
    fn wait(&self, job: i64, waiting: &Waiting) -> Result<()> {
        self.db.write_sql(|tx| {
            tx.execute(
                "UPDATE fidelity_jobs SET waiting = ?2 WHERE id = ?1 AND state = 'pending'",
                params![job, to_json(waiting)],
            )
        })?;
        Ok(())
    }

    /// A batch, and its run set on the job table with one seed per person, each running.
    fn start_batch(
        &self,
        activation: i64,
        ready: &[Ready],
        now: Time,
    ) -> Result<(i64, String, Vec<Option<Lease>>)> {
        let batch: i64 = self.db.write_sql(|tx| {
            tx.execute(
                "INSERT INTO fidelity_batches (activation, at) VALUES (?1, ?2)",
                params![activation, now.0],
            )?;
            Ok(tx.last_insert_rowid())
        })?;
        let job = run_set(batch);
        let people: Vec<&str> = ready.iter().map(|r| r.person.as_str()).collect();
        let table = JobTable::new(self.db);
        table.create(
            &job,
            ready.len() as u32,
            Some(SUBJECT),
            Some(&serde_json::json!({ "activation": activation, "people": people })),
            now,
        )?;
        let mut leases = Vec::new();
        for seed in 0..ready.len() as u32 {
            leases.push(table.start(&job, seed)?);
        }
        Ok((batch, job, leases))
    }

    /// Claim each read in one transaction, checking again against the reads on record:
    /// a read another worker claimed first leaves this one unclaimed. Nothing is claimed
    /// once the activation is no longer the one in effect.
    fn claim(&self, activation: i64, batch: i64, ready: &[Ready], now: Time) -> Result<Vec<Read>> {
        Ok(self.db.write_sql(|tx| {
            if latest_n(tx)? != Some(activation) {
                return Ok(Vec::new());
            }
            let mut claimed = Vec::new();
            let mut prior: Option<Time> = None;
            for (seed, r) in ready.iter().enumerate() {
                let pending: bool = tx.query_row(
                    "SELECT EXISTS (SELECT 1 FROM fidelity_jobs
                         WHERE id = ?1 AND state = 'pending' AND activation = ?2)",
                    params![r.job, activation],
                    |x| x.get(0),
                )?;
                if !pending {
                    continue;
                }
                let last = last_read(tx, &r.person)?;
                if let Some(l) = &last {
                    if now < l.at.plus(COOLDOWN) || r.split.check_from() <= l.last_stimulus {
                        continue;
                    }
                    prior = prior.max(Some(l.at));
                }
                tx.execute(
                    "INSERT INTO fidelity_reads (person, activation, batch, seed, at, accept_from,
                         check_from, last_stimulus, cases)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
                    params![
                        r.person.as_str(),
                        activation,
                        batch,
                        seed as i64,
                        now.0,
                        r.split.accept_from().0,
                        r.split.check_from().0,
                        r.last_stimulus.0,
                        r.cases as i64,
                    ],
                )?;
                let n = tx.last_insert_rowid();
                tx.execute(
                    "UPDATE fidelity_jobs SET state = 'claimed', read = ?2, waiting = ?3
                     WHERE id = ?1",
                    params![
                        r.job,
                        n,
                        to_json(&Waiting::Checking {
                            activation,
                            read: n
                        })
                    ],
                )?;
                claimed.push(n);
            }
            if !claimed.is_empty() {
                tx.execute(
                    "UPDATE fidelity_reads SET last_checked = ?2 WHERE batch = ?1",
                    params![batch, prior.map(|t| t.0)],
                )?;
            }
            let mut q = tx.prepare(&format!("SELECT {READ} FROM fidelity_reads WHERE n = ?1"))?;
            claimed
                .into_iter()
                .map(|n| q.query_row([n], read_row))
                .collect()
        })?)
    }

    /// Store what each claimed read found, under the activation it was claimed for. A
    /// result whose activation is no longer in effect is kept and marked obsolete.
    fn complete(
        &self,
        claimed: &[Read],
        report: &Result<Report, Refused>,
        replies: &BTreeMap<&EntityId, usize>,
        now: Time,
    ) -> Result<()> {
        Ok(self.db.write_sql(|tx| {
            let current = latest_n(tx)?;
            for read in claimed {
                let found = match report {
                    Ok(r) => r
                        .get(&read.person)
                        .map(judged)
                        .ok_or_else(|| "the harness returned no result for this person".to_owned()),
                    Err(e) => Err(e.to_string()),
                };
                let (verdict, shortfalls, numbers, n_replies, why) = match found {
                    Ok((v, s, n, r)) => (v, s, n, r, None),
                    Err(why) => (
                        Verdict::Interrupted,
                        Vec::new(),
                        None,
                        replies.get(&read.person).copied().unwrap_or(0),
                        Some(why),
                    ),
                };
                tx.execute(
                    "INSERT INTO fidelity_results (read, person, activation, verdict, obsolete,
                         replies, shortfalls, numbers, why, at)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
                    params![
                        read.n,
                        read.person.as_str(),
                        read.activation,
                        verdict.as_str(),
                        i64::from(current != Some(read.activation)),
                        n_replies as i64,
                        to_json(&shortfalls),
                        numbers.as_ref().map(to_json),
                        why,
                        now.0
                    ],
                )?;
                tx.execute(
                    "UPDATE fidelity_jobs SET state = ?2, waiting = NULL, closed_at = ?3
                     WHERE read = ?1",
                    params![
                        read.n,
                        if verdict == Verdict::Interrupted {
                            "interrupted"
                        } else {
                            "done"
                        },
                        now.0
                    ],
                )?;
            }
            Ok(())
        })?)
    }

    /// The run set of a batch has ended: mark it, and let the job table report it done.
    fn end_batch(&self, batch: i64, job: &str, now: Time) -> Result<()> {
        JobTable::new(self.db).report(job, now)?;
        self.db.write_sql(|tx| {
            tx.execute(
                "UPDATE fidelity_batches SET ended = ?2 WHERE n = ?1",
                params![batch, now.0],
            )
        })?;
        Ok(())
    }

    /// A read the server stopped in the middle of is spent: at the next run its result is
    /// "interrupted", and its seed on the job table ends as failed. A run set started
    /// before a claim that never came ends the same way. A seed still running belongs to
    /// a check in flight and is left alone.
    fn close_interrupted(&self, now: Time) -> Result<()> {
        let open: Vec<(i64, i64)> = self.db.read_sql(|c| {
            let mut q = c.prepare(
                "SELECT n, at FROM fidelity_batches WHERE ended IS NULL AND at < ?1 ORDER BY n",
            )?;
            let rows = q.query_map([now.0], |r| Ok((r.get(0)?, r.get(1)?)))?;
            rows.collect()
        })?;
        let table = JobTable::new(self.db);
        for (batch, _) in open {
            let job = run_set(batch);
            let seeds = table.seeds(&job)?;
            if seeds.iter().any(|s| s.state == SeedState::Running) {
                continue;
            }
            for seed in seeds.iter().filter(|s| s.state == SeedState::Queued) {
                let read: Option<Read> = self.db.read_sql(|c| {
                    c.query_row(
                        &format!(
                            "SELECT {READ} FROM fidelity_reads WHERE batch = ?1 AND seed = ?2"
                        ),
                        params![batch, seed.seed],
                        read_row,
                    )
                    .optional()
                })?;
                let mut done = false;
                if let Some(read) = read {
                    done = self.interrupted(&read, now)?;
                }
                end(&table, &job, seed.seed, None, done, now)?;
            }
            self.end_batch(batch, &job, now)?;
        }
        Ok(())
    }

    /// Record a claimed read with no result as interrupted. Returns whether it had a
    /// result after all.
    fn interrupted(&self, read: &Read, now: Time) -> Result<bool> {
        Ok(self.db.write_sql(|tx| {
            let had: bool = tx.query_row(
                "SELECT EXISTS (SELECT 1 FROM fidelity_results WHERE read = ?1)",
                [read.n],
                |r| r.get(0),
            )?;
            if had {
                return Ok(true);
            }
            let current = latest_n(tx)?;
            let replies: i64 = tx
                .query_row(
                    "SELECT coalesce(max(replies), 0) FROM fidelity_people WHERE person = ?1",
                    [read.person.as_str()],
                    |r| r.get(0),
                )
                .unwrap_or(0);
            tx.execute(
                "INSERT INTO fidelity_results (read, person, activation, verdict, obsolete,
                     replies, shortfalls, numbers, why, at)
                 VALUES (?1, ?2, ?3, 'interrupted', ?4, ?5, '[]', NULL, ?6, ?7)",
                params![
                    read.n,
                    read.person.as_str(),
                    read.activation,
                    i64::from(current != Some(read.activation)),
                    replies,
                    "the check stopped before it finished; its read is spent",
                    now.0
                ],
            )?;
            tx.execute(
                "UPDATE fidelity_jobs SET state = 'interrupted', waiting = NULL, closed_at = ?2
                 WHERE read = ?1",
                params![read.n, now.0],
            )?;
            Ok(false)
        })?)
    }
}

/// The run set of a batch on the job table.
fn run_set(batch: i64) -> String {
    format!("fidelity-{batch}")
}

/// End a seed of a run set: done, or failed. A read is never tried again, so a failure
/// that the table would put back in the queue for its second try takes that try at once
/// and fails it too, reading nothing.
fn end(
    table: &JobTable,
    job: &str,
    seed: u32,
    lease: Option<Lease>,
    done: bool,
    now: Time,
) -> Result<()> {
    let mut lease = match lease {
        Some(l) => Some(l),
        None => table.start(job, seed)?,
    };
    while let Some(l) = lease.take() {
        if done {
            table.finish(l, now)?;
        } else if table.fail(l, now)? == SeedState::Queued {
            lease = table.start(job, seed)?;
        }
    }
    Ok(())
}

/// Run package 2.3's harness on the people claimed. Their own cards are tested; every
/// other card only stands in for the swap check, since no answer of theirs is loaded.
fn check(
    inputs: &dyn Inputs,
    ready: &[Ready],
    claimed: &[Read],
    swaps: Vec<Card>,
    cases: &[Case],
    now: Time,
) -> Result<Report, Refused> {
    // The answers must cut where the dates did, or the read claimed is not the one run.
    for read in claimed {
        let mine: Vec<&Case> = cases.iter().filter(|c| c.person == read.person).collect();
        let cut = Split::new(mine)?.check_from();
        if cut != read.check_from {
            return Err(Refused::Invalid(format!(
                "the cases of {} cut at {cut}, not at {} as claimed",
                read.person, read.check_from
            )));
        }
    }
    let mut cards: Vec<Card> = ready.iter().filter_map(|r| r.card.clone()).collect();
    cards.extend(swaps);
    let buckets = inputs.delay_buckets();
    let last_checked = claimed.first().and_then(|r| r.last_checked);
    harness::run(&Run {
        cases,
        cards: &cards,
        delay_buckets: &buckets,
        persona: inputs.persona(),
        seed: inputs.seed(),
        samples: inputs.samples(),
        last_checked,
        now,
    })
}

/// A harness result as stored: the verdict, the shortfalls by name, the numbers and the
/// replies.
fn judged(f: &harness::Fidelity) -> (Verdict, Vec<String>, Option<Numbers>, usize) {
    let (verdict, shortfalls) = match &f.verdict {
        Judged::Passed => (Verdict::Passed, Vec::new()),
        Judged::Failed(why) => (Verdict::Failed, why.iter().map(shortfall).collect()),
        Judged::NotTested => (Verdict::NotTestedYet, Vec::new()),
    };
    (
        verdict,
        shortfalls,
        f.numbers.as_ref().map(numbers),
        f.replies,
    )
}

fn shortfall(s: &Shortfall) -> String {
    match s {
        Shortfall::Gain => "gain".into(),
        Shortfall::GainInterval => "gain_interval".into(),
        Shortfall::Spread => "spread".into(),
        Shortfall::Swap(p) => format!("swap:{p}"),
        Shortfall::NoCardToSwap => "no_card_to_swap".into(),
    }
}

fn scores(s: &harness::Scores) -> Scores {
    Scores {
        forecasts: s.forecasts,
        model: s.model,
        baselines: s.baselines.clone(),
        beats_baselines: s.beats_baselines,
    }
}

fn numbers(n: &harness::Numbers) -> Numbers {
    Numbers {
        check_from: n.check_from,
        cases: n.cases,
        accuracy: n.accuracy,
        baseline_accuracy: n.baseline_accuracy,
        gain: Gain {
            low: n.gain.low,
            estimate: n.gain.estimate,
            high: n.gain.high,
            level: harness::GAIN_LEVEL,
        },
        spread: Spread {
            real: n.spread.real,
            simulated: n.spread.simulated,
            ratio: n.spread.ratio(),
            holds: n.spread.holds(),
        },
        swaps: n
            .swaps
            .iter()
            .map(|s| Swap {
                card_of: s.card_of.clone(),
                own: s.own,
                swapped: s.swapped,
                worse: s.worse(),
            })
            .collect(),
        silence: scores(&n.silence),
        delay: scores(&n.delay),
        stance: scores(&n.stance),
        failed: n.failed,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(person: &str, i: usize, replied: bool) -> Dates {
        Dates {
            id: format!("{person}-{i}"),
            person: EntityId::new(person),
            at: Time(i as i64 * 60),
            known_at: Time(i as i64 * 60 + 30),
            replied,
        }
    }

    #[test]
    fn people_are_ranked_by_messages_exchanged_and_five_are_first() {
        let mut dates = Vec::new();
        for (k, name) in ["a", "b", "c", "d", "e", "f"].iter().enumerate() {
            // Sent 10 each; replies 6 down to 1.
            for i in 0..10 {
                dates.push(d(name, i, i < 6 - k));
            }
        }
        // Sent 30, one reply: fewest replies, most messages exchanged.
        for i in 0..30 {
            dates.push(d("g", i, i == 0));
        }
        let c = counts(&dates);
        assert_eq!(c[&EntityId::new("g")].messages, 31);
        assert_eq!(c[&EntityId::new("g")].rank, Some(1));
        assert_eq!(c[&EntityId::new("a")].messages, 16);
        assert_eq!(c[&EntityId::new("a")].rank, Some(2));
        assert_eq!(c[&EntityId::new("d")].rank, Some(5));
        assert_eq!(c[&EntityId::new("e")].rank, None);
        assert_eq!(c[&EntityId::new("f")].rank, None);
        assert_eq!(c[&EntityId::new("f")].replies, 1);
    }
}
