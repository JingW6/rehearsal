//! Reference data (Build 12; design §03 "Reference data": "rates and rule tables to start
//! from, each with its origin, date, population and licence ... Always grounded as
//! assumed. Version pinned. Replaced when your own history beats it in a backtest").
//!
//! - A pack's reference table is grounded as assumed, with its origin, date, population
//!   and licence, which are required. The first version grounded is pinned, by its
//!   content hash. A later version is kept beside it and is not used until you re-pin.
//! - A rate in the pinned table is replaced when your own history beats it: fitted on the
//!   oldest 60% of the settled questions it predicts, your own rate must score strictly
//!   better on the next 20%. The replacement is fitted, and belongs to that pinned
//!   version: re-pinning starts again from the table.

use std::collections::BTreeMap;

use kernel::ledger::digest;
use kernel::nouns::{QuestionTemplateId, Time};
use kernel::schema::Grounding;
use scoring::ledger::Ledger;
use serde::{Deserialize, Serialize};
use store::rusqlite::{OptionalExtension, params};

use crate::gate::{Verdict, backtest};
use crate::refit::outcomes;
use crate::util::{brier01, from_json, to_json};
use crate::{Learn, LearnError, Result};

/// A reference table a pack ships.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Reference {
    pub name: String,
    /// Where it comes from.
    pub origin: String,
    /// When it was measured or published.
    pub date: String,
    /// Who it describes.
    pub population: String,
    pub licence: String,
    /// Rates, each between 0 and 1, by key.
    pub rates: BTreeMap<String, f64>,
}

impl Reference {
    /// Its content hash: what a pin names.
    pub fn hash(&self) -> String {
        digest(self)[..16].to_owned()
    }

    fn check(&self) -> Result<()> {
        for (what, v) in [
            ("name", &self.name),
            ("origin", &self.origin),
            ("date", &self.date),
            ("population", &self.population),
            ("licence", &self.licence),
        ] {
            if v.trim().is_empty() {
                return Err(LearnError::Invalid(format!(
                    "reference data needs its {what}"
                )));
            }
        }
        if let Some((k, r)) = self
            .rates
            .iter()
            .find(|(_, r)| !(0.0..=1.0).contains(*r) || r.is_nan())
        {
            return Err(LearnError::Invalid(format!("rate {k} is {r}, not in 0..1")));
        }
        Ok(())
    }
}

/// A rate as it stands, with how it is grounded.
#[derive(Clone, Debug, PartialEq)]
pub struct InForce {
    pub rate: f64,
    pub grounding: Grounding,
    /// The pinned table's hash.
    pub hash: String,
}

impl Learn<'_> {
    /// Ground a pack's reference table as assumed. The first version is pinned; a later
    /// one is kept, unpinned. Returns the table's hash.
    pub fn ground(&self, pack: &str, reference: &Reference, now: Time) -> Result<String> {
        reference.check()?;
        let hash = reference.hash();
        let pinned = self.pinned(pack, &reference.name)?.is_some();
        self.db.write_sql(|tx| {
            tx.execute(
                "INSERT OR IGNORE INTO learn_references (pack, name, hash, reference, pinned, at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                params![
                    pack,
                    reference.name,
                    hash,
                    to_json(reference),
                    !pinned,
                    now.0
                ],
            )
        })?;
        Ok(hash)
    }

    /// The pinned version of a table.
    pub fn pinned(&self, pack: &str, name: &str) -> Result<Option<Reference>> {
        let row: Option<String> = self.db.read_sql(|c| {
            c.query_row(
                "SELECT reference FROM learn_references
                 WHERE pack = ?1 AND name = ?2 AND pinned = 1",
                params![pack, name],
                |r| r.get(0),
            )
            .optional()
        })?;
        row.map(|r| from_json(&r, "a reference table")).transpose()
    }

    /// Pin another version you have grounded.
    pub fn repin(&self, pack: &str, name: &str, hash: &str) -> Result<()> {
        let have: bool = self.db.read_sql(|c| {
            c.query_row(
                "SELECT count(*) = 1 FROM learn_references
                 WHERE pack = ?1 AND name = ?2 AND hash = ?3",
                params![pack, name, hash],
                |r| r.get(0),
            )
        })?;
        if !have {
            return Err(LearnError::Invalid(format!(
                "no version {hash} of {pack}/{name}"
            )));
        }
        self.db.write_sql(|tx| {
            tx.execute(
                "UPDATE learn_references SET pinned = (hash = ?3) WHERE pack = ?1 AND name = ?2",
                params![pack, name, hash],
            )
        })?;
        Ok(())
    }

    /// A rate as it stands at `at`: your own, where your history beat the table, else the
    /// pinned table's, assumed.
    pub fn in_force(&self, pack: &str, name: &str, key: &str, at: Time) -> Result<Option<InForce>> {
        let Some(table) = self.pinned(pack, name)? else {
            return Ok(None);
        };
        let hash = table.hash();
        let own: Option<f64> = self.db.read_sql(|c| {
            c.query_row(
                "SELECT value FROM learn_reference_replaced
                 WHERE pack = ?1 AND name = ?2 AND key = ?3 AND hash = ?4 AND at <= ?5",
                params![pack, name, key, hash, at.0],
                |r| r.get(0),
            )
            .optional()
        })?;
        Ok(match (own, table.rates.get(key)) {
            (Some(rate), _) => Some(InForce {
                rate,
                grounding: Grounding::Fitted,
                hash,
            }),
            (None, Some(&rate)) => Some(InForce {
                rate,
                grounding: Grounding::Assumed,
                hash,
            }),
            (None, None) => None,
        })
    }

    /// Back-test your own history against one rate of the pinned table, as the
    /// probability of the first outcome of `template`'s questions; replace the rate if
    /// your own scores strictly better. `None` when there are too few settled questions,
    /// or the rate is already replaced.
    pub fn challenge(
        &self,
        ledger: &Ledger,
        pack: &str,
        name: &str,
        key: &str,
        template: &QuestionTemplateId,
        now: Time,
    ) -> Result<Option<Verdict>> {
        let Some(current) = self.in_force(pack, name, key, now)? else {
            return Err(LearnError::Invalid(format!(
                "{pack}/{name} has no rate {key}"
            )));
        };
        if current.grounding != Grounding::Assumed {
            return Ok(None);
        }
        let table = current.rate;
        let items = outcomes(ledger, template, now, |_| true);
        let Some((own, verdict)) = backtest(
            items,
            |tune| {
                let yes = tune.iter().filter(|o| o.yes).count();
                Some((yes as f64 + 1.0) / (tune.len() as f64 + 2.0))
            },
            |_, o| Ok(brier01(table, o.yes)),
            |own, o| Ok(brier01(*own, o.yes)),
        )?
        else {
            return Ok(None);
        };
        self.record_gate(&format!("reference:{pack}/{name}/{key}"), &verdict, now)?;
        if verdict.kept {
            self.db.write_sql(|tx| {
                tx.execute(
                    "INSERT INTO learn_reference_replaced (pack, name, key, hash, value, at)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                    params![pack, name, key, current.hash, own, now.0],
                )
            })?;
        }
        Ok(Some(verdict))
    }
}
