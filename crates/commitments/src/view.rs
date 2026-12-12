//! What the items command and the context of an entity show (Builds 11 and 12): open
//! items in both directions, the "maybe" list, each owner's record on dated promises,
//! and extraction's score per source.

use kernel::nouns::{EntityId, Span, Time};
use scoring::calendar::WorkingHours;
use serde::Serialize;

use crate::extract::People;
use crate::item::{self, Item, Party, State};
use crate::kept::KeptRate;
use crate::sources::SourceScore;
use crate::{AT_RISK_BELOW, AT_RISK_DAYS, Commitments, MAYBE_FOR, Result};

/// One item as a list shows it.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Shown {
    #[serde(flatten)]
    pub item: Item,
    /// Past its date, inside the grace.
    pub late: bool,
    /// The kept-by-date forecast is under 50% with 2 working days or fewer left.
    pub at_risk: bool,
    /// The owner's record on dated promises.
    pub record_of_owner: KeptRate,
    /// For an item in "maybe": when it leaves the list if no one answers.
    pub leaves_at: Option<Time>,
}

/// The items command's view.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Lists {
    pub you_owe: Vec<Shown>,
    pub owed_to_you: Vec<Shown>,
    pub maybe: Vec<Shown>,
    pub sources: Vec<SourceScore>,
}

/// Which way a promise goes, from you.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Way {
    YouOwe,
    OwedToYou,
}

/// One promise between you and an entity, for its context.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Between {
    pub item: String,
    pub way: Way,
    /// The owner is a speaker no one has named.
    pub unnamed: bool,
    pub state: State,
    pub what: String,
    pub sentence: String,
    pub due: Option<Time>,
}

/// Whether at most `days` working days are left before `due`: a second more of working
/// time than that passes only after it.
fn few_days_left(hours: &WorkingHours, now: Time, due: Time, days: i64) -> bool {
    match hours.after(now, Span(days * hours.day().0 + 1)) {
        Ok(after) => after > due,
        Err(_) => due.since(now).0 <= days * 86_400,
    }
}

impl Commitments<'_> {
    /// One item.
    pub fn item(&self, id: &str) -> Result<Option<Item>> {
        Ok(self.db.read_sql(|c| item::one(c, id))?)
    }

    /// Every item, in the order found.
    pub fn all(&self) -> Result<Vec<Item>> {
        Ok(self.db.read_sql(|c| item::query(c, "1", &[]))?)
    }

    /// Show one item as of `now`.
    pub fn shown(&self, item: Item, hours: &WorkingHours, now: Time) -> Result<Shown> {
        let record_of_owner = self.kept_rate(&item.owner.key(), now)?;
        let open = item.state == State::Open;
        let at_risk = open
            && item.due.is_some_and(|due| {
                now <= due
                    && item.p_kept.is_some_and(|p| p < AT_RISK_BELOW)
                    && few_days_left(hours, now, due, AT_RISK_DAYS)
            });
        Ok(Shown {
            late: item.late(now),
            at_risk,
            record_of_owner,
            leaves_at: (item.state == State::Maybe).then(|| item.listed_at.plus(MAYBE_FOR)),
            item,
        })
    }

    /// Open items in both directions, the "maybe" list, and the score per source.
    pub fn lists(&self, hours: &WorkingHours, now: Time) -> Result<Lists> {
        let live = self
            .db
            .read_sql(|c| item::query(c, "i.state IN ('maybe', 'open')", &[]))?;
        let mut lists = Lists {
            you_owe: Vec::new(),
            owed_to_you: Vec::new(),
            maybe: Vec::new(),
            sources: self.sources()?,
        };
        for item in live {
            let shown = self.shown(item, hours, now)?;
            match (shown.item.state, shown.item.owner.is_you()) {
                (State::Maybe, _) => lists.maybe.push(shown),
                (_, true) => lists.you_owe.push(shown),
                (_, false) => lists.owed_to_you.push(shown),
            }
        }
        let by_date = |a: &Shown, b: &Shown| {
            let when = |s: &Shown| s.item.due.or(s.item.review_at).unwrap_or(Time::LATEST);
            when(a).cmp(&when(b))
        };
        lists.you_owe.sort_by(by_date);
        lists.owed_to_you.sort_by(by_date);
        lists
            .maybe
            .sort_by_key(|s| std::cmp::Reverse(s.item.listed_at));
        Ok(lists)
    }

    /// The live promises between you and `entity`: what you owe them and what they owe
    /// you. A party is the entity when it was found to be, when `people` says its handle
    /// is theirs, or when its handle is the entity's id.
    pub fn between(&self, entity: &EntityId, people: &dyn People) -> Result<Vec<Between>> {
        let live = self
            .db
            .read_sql(|c| item::query(c, "i.state IN ('maybe', 'open')", &[]))?;
        let is = |p: &Party| match p {
            Party::Person { handle, entity: e } => {
                e.as_ref() == Some(entity)
                    || people.entity(handle).as_ref() == Some(entity)
                    || handle == entity.as_str()
            }
            _ => false,
        };
        Ok(live
            .into_iter()
            .filter_map(|i| {
                let way = if i.owner.is_you() && is(&i.to) {
                    Way::YouOwe
                } else if i.to.is_you() && is(&i.owner) {
                    Way::OwedToYou
                } else {
                    return None;
                };
                Some(Between {
                    item: i.id,
                    way,
                    unnamed: i.owner.is_unnamed(),
                    state: i.state,
                    what: i.what,
                    sentence: i.sentence,
                    due: i.due,
                })
            })
            .collect())
    }
}
