//! The date split (§08 "Prompt and schema changes"; §14 "Leaky backtests"): the oldest
//! 60% of settled forecasts to tune, the next 20% to accept, and the newest 20% checked
//! at most once a month.
//!
//! Items are ordered by the date of their stimulus, and the split is cut by count. Items
//! dated the same as a cut all go to the later side, so every item on an earlier side is
//! dated strictly before the cut. A training side holds only items whose outcome was
//! known before its cut: an item sent before the cut and answered after it was not known
//! then, and is left out rather than learnt from. Anything else placed on a training
//! side, such as the records a card was built from, is [admitted](Split::admit) only if
//! it both happened and was available before the cut.

use kernel::ledger::Resolved;
use kernel::nouns::{EntityId, ForecastId, QuestionTemplateId, Span, Time, Value};
use scoring::ledger::Ledger;

use crate::Refused;

/// The share of settled items, oldest first, that tune.
pub const TUNE: f64 = 0.6;
/// The share after those that accepts. The rest, the newest, are checked.
pub const ACCEPT: f64 = 0.2;
/// How often the newest 20% may be read: monthly at most.
pub const CHECK_EVERY: Span = Span(30 * 86_400);

/// An item on two clocks, such as a settled forecast or a source record.
pub trait Dated {
    /// Unique among the items split; it orders items dated the same.
    fn key(&self) -> &str;
    /// The date it is split by: when its stimulus came.
    fn at(&self) -> Time;
    /// When its outcome, or the record itself, first became known.
    fn known_at(&self) -> Time;
}

impl<T: Dated> Dated for &T {
    fn key(&self) -> &str {
        (**self).key()
    }
    fn at(&self) -> Time {
        (**self).at()
    }
    fn known_at(&self) -> Time {
        (**self).known_at()
    }
}

/// Settled items cut by date into a side to tune, a side to accept and a side to check.
#[derive(Clone, Debug, PartialEq)]
pub struct Split<T> {
    /// Oldest first.
    items: Vec<T>,
    /// The first item to accept, and the first to check.
    accept_from: usize,
    check_from: usize,
}

impl<T: Dated> Split<T> {
    pub fn new(mut items: Vec<T>) -> Result<Split<T>, Refused> {
        items.sort_by(|a, b| (a.at(), a.key()).cmp(&(b.at(), b.key())));
        let n = items.len();
        // A cut at `i` puts every item dated the same as item `i` on the later side.
        let cut = |share: f64| {
            let mut i = (n as f64 * share).floor() as usize;
            while i > 0 && i < n && items[i - 1].at() == items[i].at() {
                i -= 1;
            }
            i
        };
        let (accept_from, check_from) = (cut(TUNE), cut(TUNE + ACCEPT));
        if accept_from == 0 || check_from <= accept_from || check_from >= n {
            return Err(Refused::TooFew { settled: n });
        }
        Ok(Split {
            items,
            accept_from,
            check_from,
        })
    }

    /// The date of the first item to accept. Every item to tune is dated before it.
    pub fn accept_from(&self) -> Time {
        self.items[self.accept_from].at()
    }

    /// The date of the first item to check. Every item to tune or accept is dated before
    /// it.
    pub fn check_from(&self) -> Time {
        self.items[self.check_from].at()
    }

    /// The oldest 60%, less those whose outcome was not known before the cut to accept.
    pub fn tune(&self) -> Vec<&T> {
        known_before(&self.items[..self.accept_from], self.accept_from())
    }

    /// The next 20%.
    pub fn accept(&self) -> &[T] {
        &self.items[self.accept_from..self.check_from]
    }

    /// The oldest 80%, less those whose outcome was not known before the cut to check:
    /// what the fidelity test fits on.
    pub fn fit(&self) -> Vec<&T> {
        known_before(&self.items[..self.check_from], self.check_from())
    }

    /// The newest 20%, if it was last read a month ago or more, or never. The caller
    /// keeps when it was last read; the harness keeps nothing.
    pub fn check(&self, last_checked: Option<Time>, now: Time) -> Result<&[T], Refused> {
        if let Some(last) = last_checked {
            let next = last.plus(CHECK_EVERY);
            if now < next {
                return Err(Refused::CheckedRecently { last, next });
            }
        }
        Ok(&self.items[self.check_from..])
    }

    /// Both dates must precede the holdout. An old record may be a new backfill.
    pub fn admit(&self, records: impl IntoIterator<Item = impl Dated>) -> Result<(), Refused> {
        let cut = self.check_from();
        for record in records {
            if record.at() >= cut {
                return Err(Refused::Leak {
                    record: record.key().to_owned(),
                    at: record.at(),
                    cut,
                });
            }
            if record.known_at() >= cut {
                return Err(Refused::Unavailable {
                    item: format!("record {}", record.key()),
                    recorded_at: record.known_at(),
                    cut,
                });
            }
        }
        Ok(())
    }
}

fn known_before<T: Dated>(items: &[T], cut: Time) -> Vec<&T> {
    items.iter().filter(|i| i.known_at() < cut).collect()
}

// ---------------------------------------------------------------------------
// Settled forecasts

/// A forecast whose current row found a value: its question's subject and opening, and
/// what was found.
#[derive(Clone, Debug, PartialEq)]
pub struct Settled {
    pub forecast: ForecastId,
    pub template: QuestionTemplateId,
    pub subject: EntityId,
    /// When its question opened: the stimulus.
    pub opened: Time,
    /// When its current row was recorded.
    pub recorded_at: Time,
    pub found: Value,
}

impl Dated for Settled {
    fn key(&self) -> &str {
        self.forecast.as_str()
    }
    fn at(&self) -> Time {
        self.opened
    }
    fn known_at(&self) -> Time {
        self.recorded_at
    }
}

/// Every settled forecast in the ledger, live or backtest: those whose current row,
/// after corrections, is a value. Open and void forecasts are left out.
pub fn settled(ledger: &Ledger) -> Vec<Settled> {
    ledger
        .forecasts()
        .iter()
        .filter_map(|f| {
            let row = ledger.current(&f.id)?;
            let Resolved::Value(found) = &row.found else {
                return None;
            };
            Some(Settled {
                forecast: f.id.clone(),
                template: f.question.template.clone(),
                subject: f.question.subject.clone(),
                opened: f.question.opened,
                recorded_at: row.recorded_at,
                found: found.clone(),
            })
        })
        .collect()
}
