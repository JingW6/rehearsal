//! Settling (§07 step 4; §08 "Forecast", "Settling silence", "Grace", "Late evidence"):
//! the kernel's `settle` with this crate's observers and the three baselines.
//!
//! A question settles by the kernel's predicate or by the reply observer. Silence counts
//! only once every carrier is read past the due time; after the grace it is void, "not
//! observable". Late evidence adds a correction row, and the first row stays. Only the
//! observed log and the ledger are read.

use std::cell::RefCell;
use std::collections::BTreeMap;

use kernel::api::{self, KernelError, LogId, Observer, ObserverFor, Row, Settled, Store};
use kernel::ledger::{Correction, Forecast, Resolved, SettledBy, digest};
use kernel::nouns::{EntityId, ForecastId, QuestionTemplateId, Time};
use kernel::questions::{Log, Question, Reading};

use crate::baselines;
use crate::ledger::{Ledger, Settlement};
use crate::observe::{REPLY, ReplyObserver};
use crate::shadow::Scoring;

/// As first worded, `[Settle]`: silence settles when the window closes, whatever has
/// been read.
struct NoWatermark<'a>(Box<dyn Observer + 'a>);

impl Observer for NoWatermark<'_> {
    fn read(&self, log: &Log) -> Reading {
        self.0.read(&Log {
            read_to: log.read_to.max(log.now),
            ..log.clone()
        })
    }
}

/// As first worded, `[Settle]`: once a question has a row, nothing changes it.
struct Unchanged;

impl Observer for Unchanged {
    fn read(&self, _: &Log) -> Reading {
        Reading::NotYet
    }
}

fn key(q: &Question) -> (&QuestionTemplateId, &EntityId, Time) {
    (&q.template, &q.subject, q.opened)
}

/// The kernel corrects changed values. For an unchanged yes, compare the citation
/// from that very same reading, ordered by (source time, event id) by ReplyObserver.
/// A different first reply replaces the evidence only, with no new score.
struct CheckReply<'a> {
    observer: Box<dyn Observer + 'a>,
    previous: Vec<&'a Settlement>,
    revisions: &'a RefCell<BTreeMap<ForecastId, Row>>,
}

impl Observer for CheckReply<'_> {
    fn read(&self, log: &Log) -> Reading {
        let reading = self.observer.read(log);
        if let Reading::Value { value, cites } = &reading
            && value.as_text() == Some("yes")
        {
            for row in &self.previous {
                if row.cites == *cites || !matches!(&row.found, Resolved::Value(v) if v == value) {
                    continue;
                }
                let mut c = Correction {
                    id: String::new(),
                    forecast: row.forecast.clone(),
                    replaces: row.id.clone(),
                    found: row.found.clone(),
                    by: row.by.clone(),
                    cites: cites.clone(),
                    as_of: log.now,
                    recorded_at: log.now,
                };
                c.id = digest(&c);
                self.revisions
                    .borrow_mut()
                    .insert(c.forecast.clone(), Row::Correction(c));
            }
        }
        reading
    }
}

impl<'w> Scoring<'w> {
    /// What can settle a question: the reply observer for a template that names it, the
    /// kernel's predicate observer for one with a predicate.
    pub fn observers(&self) -> Box<ObserverFor<'_>> {
        let no_watermark = self.wording.no_watermark;
        let handles = &self.handles;
        Box::new(move |q: &Question| {
            let found: Box<dyn Observer + '_> = match (&q.settle, q.observer.as_deref()) {
                (None, Some(REPLY)) => Box::new(ReplyObserver::for_question(q, handles)),
                _ => Box::new(q.predicate_observer()?),
            };
            Some(if no_watermark {
                Box::new(NoWatermark(found))
            } else {
                found
            })
        })
    }

    /// Score new answers and changes of value against the three baselines. A change
    /// of first reply alone counts as a correction but does not score again.
    pub fn settle(&self, store: &dyn Store, now: Time) -> Result<Settled, KernelError> {
        let ledger = Ledger::read(store, now)?;
        // Observers receive a question, not a forecast id. Match the full question
        // and keep all forecasts of it, including those under different set-ups.
        let mut settled: BTreeMap<_, Vec<_>> = BTreeMap::new();
        for f in ledger.forecasts() {
            if let Some(row) = ledger.current(&f.id)
                && (self.wording.no_correction
                    || matches!(&row.by, SettledBy::Observer(name) if name == REPLY))
            {
                settled
                    .entry(key(&f.question))
                    .or_default()
                    .push((&f.question, row));
            }
        }
        let revisions = RefCell::new(BTreeMap::new());
        let found = self.observers();
        let observers = |q: &Question| -> Option<Box<dyn Observer + '_>> {
            let Some(candidates) = settled.get(&key(q)) else {
                return found(q);
            };
            if self.wording.no_correction {
                return Some(Box::new(Unchanged));
            }
            Some(Box::new(CheckReply {
                observer: found(q)?,
                previous: candidates
                    .iter()
                    .filter_map(|&(question, row)| (q == question).then_some(row))
                    .collect(),
                revisions: &revisions,
            }))
        };
        let baselines = |f: &Forecast| baselines::three(&ledger, f);
        let mut done = api::settle(store, now, &observers, &baselines)?;
        let rows: Vec<_> = revisions.into_inner().into_values().collect();
        if !rows.is_empty() {
            store.append(LogId::Ledger, now, &rows, None)?;
            done.corrected += rows.len();
        }
        Ok(done)
    }
}
