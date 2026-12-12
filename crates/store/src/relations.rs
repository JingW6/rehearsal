//! Relations (design §03 "Relation", §04; issue 63): typed, dated links between stored
//! entities, kept beside the entities they join. A relation is checked against the kinds
//! stored: the kind at its `from` end declares its type, and the entity at its `to` end
//! is of the kind the type names. One row per type, ends and start; a change to when it
//! ends is the row's next version.

use kernel::api::StoreError;
use kernel::nouns::{EntityId, Relation, RelationTypeId, Time};
use rusqlite::{OptionalExtension, Transaction, params};

use crate::project::kind_def;
use crate::{Db, Sql, refuse};

/// A stored relation's columns: type, from, to, since and until.
type Stored = (String, String, String, i64, Option<i64>);

/// The kind of a stored entity that is not erased.
fn kind_of(tx: &Transaction, id: &EntityId) -> Result<Option<String>, StoreError> {
    tx.query_row(
        "SELECT kind FROM entities WHERE id = ?1 AND erased = 0",
        [id.as_str()],
        |r| r.get(0),
    )
    .optional()
    .sql()
}

impl Db {
    /// Keep a relation, or restate it. Refused unless both ends are stored, the kind at
    /// its `from` end declares its type, the entity at its `to` end is of the kind the
    /// type names, and it ends after it starts.
    pub fn put_relation(&self, relation: &Relation, at: Time) -> Result<(), StoreError> {
        let r = relation;
        if r.until.is_some_and(|until| until <= r.since) {
            return refuse(format!(
                "relation {} from {} to {} ends before it starts",
                r.kind, r.from, r.to
            ));
        }
        self.tx(|tx| {
            let Some(from_kind) = kind_of(tx, &r.from)? else {
                return refuse(format!("entity {} is not stored", r.from));
            };
            let Some(to_kind) = kind_of(tx, &r.to)? else {
                return refuse(format!("entity {} is not stored", r.to));
            };
            match kind_def(tx, &from_kind)?.and_then(|k| k.relations.get(&r.kind).cloned()) {
                None => {
                    return refuse(format!("kind {from_kind} declares no relation {}", r.kind));
                }
                Some(def) if def.to.as_str() != to_kind => {
                    return refuse(format!(
                        "relation {} goes to a {}, and {} is a {to_kind}",
                        r.kind, def.to, r.to
                    ));
                }
                Some(_) => {}
            }
            let until = r.until.map(|u| u.0);
            let held: Option<(i64, Option<i64>)> = tx
                .query_row(
                    "SELECT seq, until FROM relations
                     WHERE type = ?1 AND from_entity = ?2 AND to_entity = ?3 AND since = ?4",
                    params![r.kind.as_str(), r.from.as_str(), r.to.as_str(), r.since.0],
                    |row| Ok((row.get(0)?, row.get(1)?)),
                )
                .optional()
                .sql()?;
            match held {
                None => {
                    tx.execute(
                        "INSERT INTO relations
                           (type, from_entity, to_entity, since, until, version, recorded_at)
                         VALUES (?1, ?2, ?3, ?4, ?5, 1, ?6)",
                        params![
                            r.kind.as_str(),
                            r.from.as_str(),
                            r.to.as_str(),
                            r.since.0,
                            until,
                            at.0
                        ],
                    )
                    .sql()?;
                }
                Some((_, held)) if held == until => {}
                Some((seq, _)) => {
                    tx.execute(
                        "UPDATE relations SET until = ?2, version = version + 1, recorded_at = ?3
                         WHERE seq = ?1",
                        params![seq, until, at.0],
                    )
                    .sql()?;
                }
            }
            Ok(())
        })
    }

    /// Every relation kept and not erased, in the order each was first stated.
    pub fn relations(&self) -> Result<Vec<Relation>, StoreError> {
        let rows: Vec<Stored> = self.read_sql(|c| {
            let mut q = c.prepare(
                "SELECT type, from_entity, to_entity, since, until FROM relations
                 WHERE erased = 0 ORDER BY seq",
            )?;
            let rows = q.query_map([], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))
            })?;
            rows.collect()
        })?;
        Ok(rows
            .into_iter()
            .map(|(kind, from, to, since, until)| Relation {
                kind: RelationTypeId::new(kind),
                from: EntityId::new(from),
                to: EntityId::new(to),
                since: Time(since),
                until: until.map(Time),
            })
            .collect())
    }
}
