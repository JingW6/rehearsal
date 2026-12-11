//! Settling (§07 step 4; §08 "Forecast", "Settling silence", "Grace", "Late evidence"):
//! the kernel's `settle` with this crate's observers and the three baselines.
//!
//! A question settles by the kernel's predicate or by the reply observer. Silence counts
//! only once every carrier is read past the due time; after the grace it is void, "not
//! observable". Late evidence adds a correction row, and the first row stays. Only the
//! observed log and the ledger are read.

use std::collections::BTreeSet;

use kernel::api::{self, KernelError, Observer, ObserverFor, Settled, Store};
use kernel::ledger::Forecast;
use kernel::nouns::{EntityId, QuestionTemplateId, Time};
use kernel::questions::{Log, Question, Reading};

use crate::baselines;
use crate::ledger::Ledger;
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

fn key(q: &Question) -> (QuestionTemplateId, EntityId, Time) {
    (q.template.clone(), q.subject.clone(), q.opened)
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

    /// Settle every open question as of `now`, score each new row against the three
    /// baselines, and add a correction row where late evidence changes a value.
    pub fn settle(&self, store: &dyn Store, now: Time) -> Result<Settled, KernelError> {
        let ledger = Ledger::read(store, now)?;
        let settled: BTreeSet<_> = if self.wording.no_correction {
            ledger
                .forecasts()
                .iter()
                .filter(|f| ledger.current(&f.id).is_some())
                .map(|f| key(&f.question))
                .collect()
        } else {
            BTreeSet::new()
        };
        let found = self.observers();
        let observers = |q: &Question| -> Option<Box<dyn Observer + '_>> {
            if settled.contains(&key(q)) {
                return Some(Box::new(Unchanged));
            }
            found(q)
        };
        let baselines = |f: &Forecast| baselines::three(&ledger, f);
        api::settle(store, now, &observers, &baselines)
    }
}
