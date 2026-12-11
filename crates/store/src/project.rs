//! Projections: state tables rebuilt from the logs, never the source (design §03, §04).
//!
//! - `search`: the full-text index over current observed records. A record is current
//!   when no other version supersedes it and it is not a tombstone.
//! - One typed table per kind, `kind:<pack/kind>`, with a row per entity: its keys, and
//!   each attribute in a column of its type (design §03: "Kinds are stored as typed
//!   tables, not as generic attribute-and-value rows"). An attribute with an observer is
//!   read from the records by it; one without is what was stated. `NULL` is unknown.
//!
//! The live tables are kept in step inside the transaction that appends a record,
//! restates an entity, defines a kind or erases. [`Db::rebuild_projections`] builds them
//! again from the logs alone; the two must be equal.

use std::collections::{BTreeMap, BTreeSet};

use kernel::api::StoreError;
use kernel::engine::history;
use kernel::nouns::{Entity, EntityId, Event, KindId, Time, Value};
use kernel::questions::read_attribute;
use kernel::schema::{AttributeDef, KindDef, ValueType};
use rusqlite::types::Value as SqlValue;
use rusqlite::{Connection, OptionalExtension, Transaction, params};

use crate::logs::read_events;
use crate::{Db, Sql, refuse};

/// The name of a kind's table.
pub fn kind_table(kind: &KindId) -> String {
    format!("kind:{kind}")
}

/// Every projection's content, with its column names first: what "equal" compares.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Projections {
    pub tables: BTreeMap<String, Vec<Vec<SqlValue>>>,
}

const RESERVED: [&str; 3] = ["seq", "entity", "erased"];

fn quote(name: &str) -> String {
    format!("\"{}\"", name.replace('"', "\"\""))
}

/// The text of a record the full-text index holds: its text fields, in field order.
pub(crate) fn text_of(e: &Event) -> String {
    e.fields
        .values()
        .filter_map(Value::as_text)
        .collect::<Vec<_>>()
        .join("\n")
}

// ---------------------------------------------------------------------------
// Live upkeep

/// After observed records are added: index the current ones, take the versions they
/// replace out of the index, and recompute the entities they touch.
pub(crate) fn on_observed(tx: &Transaction, added: &[(i64, &Event)]) -> Result<(), StoreError> {
    if added.is_empty() {
        return Ok(());
    }
    let mut touched: BTreeSet<String> = BTreeSet::new();
    for (seq, e) in added {
        touched.extend(e.entities.iter().map(|id| id.to_string()));
        if let Some(old) = &e.supersedes {
            let replaced: Option<(i64, String)> = tx
                .query_row(
                    "SELECT seq, entities FROM observed WHERE id = ?1",
                    [old.as_str()],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .optional()
                .sql()?;
            if let Some((old_seq, entities)) = replaced {
                tx.execute("DELETE FROM search WHERE rowid = ?1", [old_seq])
                    .sql()?;
                let entities: Vec<String> = serde_json::from_str(&entities).sql()?;
                touched.extend(entities);
            }
        }
        let superseded: bool = tx
            .query_row(
                "SELECT EXISTS (SELECT 1 FROM observed WHERE supersedes = ?1)",
                [e.id.as_str()],
                |r| r.get(0),
            )
            .sql()?;
        if !superseded && !e.deleted {
            tx.execute(
                "INSERT INTO search (rowid, text) VALUES (?1, ?2)",
                params![seq, text_of(e)],
            )
            .sql()?;
        }
    }
    refresh_entities(tx, &touched)
}

/// The observed records naming any of these entities, and the versions that supersede
/// them: everything their state is read from.
fn records_of(conn: &Connection, ids: &BTreeSet<String>) -> Result<Vec<Event>, StoreError> {
    let ids = serde_json::to_string(ids).sql()?;
    let mut found: BTreeMap<i64, Event> = read_events(
        conn,
        "observed",
        "EXISTS (SELECT 1 FROM json_each(observed.entities) j
                 WHERE j.value IN (SELECT value FROM json_each(?1)))",
        [&ids],
    )?
    .into_iter()
    .collect();
    let versions: Vec<String> = found.values().map(|e| e.id.to_string()).collect();
    let versions = serde_json::to_string(&versions).sql()?;
    found.extend(read_events(
        conn,
        "observed",
        "supersedes IN (SELECT value FROM json_each(?1))",
        [&versions],
    )?);
    Ok(found.into_values().collect())
}

/// Recompute the kind-table rows of these entities, where they are registered.
pub(crate) fn refresh_entities(tx: &Transaction, ids: &BTreeSet<String>) -> Result<(), StoreError> {
    if ids.is_empty() {
        return Ok(());
    }
    let registered: Vec<i64> = {
        let json = serde_json::to_string(ids).sql()?;
        let mut q = tx
            .prepare("SELECT seq FROM entities WHERE id IN (SELECT value FROM json_each(?1))")
            .sql()?;
        let seqs = q.query_map([&json], |r| r.get(0)).sql()?;
        seqs.collect::<Result<_, _>>().sql()?
    };
    if registered.is_empty() {
        return Ok(());
    }
    let records = records_of(tx, ids)?;
    let known = history(&records, Time::LATEST, Time::LATEST);
    let mut kinds: BTreeMap<String, Option<KindDef>> = BTreeMap::new();
    for seq in registered {
        write_row(tx, seq, &known, &mut kinds)?;
    }
    Ok(())
}

/// Rewrite one registration's row; an erased one becomes a row with no content.
pub(crate) fn refresh_registration(tx: &Transaction, seq: i64) -> Result<(), StoreError> {
    write_row(tx, seq, &[], &mut BTreeMap::new())
}

/// One entity registration, as stored.
struct Registered {
    entity: Option<Entity>,
    kind: KindId,
}

fn registered(conn: &Connection, seq: i64) -> Result<Registered, StoreError> {
    let (id, kind, keys, stated): (Option<String>, String, String, String) = conn
        .query_row(
            "SELECT id, kind, keys, stated FROM entities WHERE seq = ?1",
            [seq],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )
        .sql()?;
    let kind = KindId::new(kind);
    let entity = match id {
        Some(id) => Some(Entity {
            id: EntityId::new(id),
            kind: kind.clone(),
            keys: serde_json::from_str(&keys).sql()?,
            stated: serde_json::from_str(&stated).sql()?,
        }),
        None => None,
    };
    Ok(Registered { entity, kind })
}

/// The latest definition of a kind.
pub(crate) fn kind_def(conn: &Connection, kind: &str) -> Result<Option<KindDef>, StoreError> {
    let def: Option<String> = conn
        .query_row(
            "SELECT definition FROM kinds WHERE kind = ?1 ORDER BY version DESC LIMIT 1",
            [kind],
            |r| r.get(0),
        )
        .optional()
        .sql()?;
    def.map(|d| serde_json::from_str(&d).sql()).transpose()
}

/// Write one entity's row in its kind's table from the records it is read from. An
/// erased registration leaves a row with no content.
fn write_row(
    tx: &Transaction,
    seq: i64,
    known: &[Event],
    kinds: &mut BTreeMap<String, Option<KindDef>>,
) -> Result<(), StoreError> {
    let reg = registered(tx, seq)?;
    let def = match kinds.get(reg.kind.as_str()) {
        Some(def) => def.clone(),
        None => {
            let def = kind_def(tx, reg.kind.as_str())?;
            kinds.insert(reg.kind.to_string(), def.clone());
            def
        }
    };
    let Some(def) = def else {
        return refuse(format!("kind {} is not defined", reg.kind));
    };
    let mut columns = vec!["seq".to_owned(), "entity".to_owned(), "erased".to_owned()];
    let mut values: Vec<SqlValue> = vec![SqlValue::Integer(seq)];
    match &reg.entity {
        Some(entity) => {
            values.push(SqlValue::Text(entity.id.to_string()));
            values.push(SqlValue::Integer(0));
            for key in &def.keys {
                columns.push(format!("key:{key}"));
                values.push(
                    entity
                        .keys
                        .get(key)
                        .map_or(SqlValue::Null, |k| SqlValue::Text(k.clone())),
                );
            }
            for (name, attr) in &def.attributes {
                columns.push(name.clone());
                let value = match &attr.observer {
                    Some(p) => read_attribute(p, &entity.id, known, Time::LATEST),
                    None => entity.stated.get(name).cloned(),
                };
                values.push(to_sql(attr, value));
            }
        }
        None => {
            values.push(SqlValue::Null);
            values.push(SqlValue::Integer(1));
        }
    }
    let sql = format!(
        "INSERT OR REPLACE INTO {} ({}) VALUES ({})",
        quote(&kind_table(&def.kind)),
        columns
            .iter()
            .map(|c| quote(c))
            .collect::<Vec<_>>()
            .join(", "),
        (1..=values.len())
            .map(|i| format!("?{i}"))
            .collect::<Vec<_>>()
            .join(", "),
    );
    tx.execute(&sql, rusqlite::params_from_iter(values)).sql()?;
    Ok(())
}

/// An attribute's value in its column's type. A value of another type is unknown.
fn to_sql(attr: &AttributeDef, value: Option<Value>) -> SqlValue {
    match (attr.value_type, value) {
        (ValueType::Number, Some(Value::Number(n))) if n.is_finite() => SqlValue::Real(n),
        (ValueType::Text | ValueType::Date, Some(Value::Text(t))) => SqlValue::Text(t),
        (ValueType::Enum, Some(Value::Text(t))) if attr.values.contains(&t) => SqlValue::Text(t),
        (ValueType::Bool, Some(Value::Bool(b))) => SqlValue::Integer(i64::from(b)),
        _ => SqlValue::Null,
    }
}

fn column_sql(name: &str, attr: &AttributeDef) -> String {
    let col = quote(name);
    match attr.value_type {
        ValueType::Number => format!("{col} REAL"),
        ValueType::Text | ValueType::Date => format!("{col} TEXT"),
        ValueType::Bool => format!("{col} INTEGER CHECK ({col} IN (0, 1))"),
        ValueType::Enum => {
            let values: Vec<String> = attr
                .values
                .iter()
                .map(|v| format!("'{}'", v.replace('\'', "''")))
                .collect();
            format!("{col} TEXT CHECK ({col} IN ({}))", values.join(", "))
        }
    }
}

/// Make a kind's typed table afresh, and fill it from every entity of the kind.
fn build_kind(tx: &Transaction, def: &KindDef, known: &[Event]) -> Result<(), StoreError> {
    let table = quote(&kind_table(&def.kind));
    let mut columns = vec![
        "seq INTEGER PRIMARY KEY".to_owned(),
        "entity TEXT UNIQUE".to_owned(),
        "erased INTEGER NOT NULL DEFAULT 0 CHECK (erased IN (0, 1))".to_owned(),
    ];
    columns.extend(
        def.keys
            .iter()
            .map(|k| format!("{} TEXT", quote(&format!("key:{k}")))),
    );
    columns.extend(
        def.attributes
            .iter()
            .map(|(name, attr)| column_sql(name, attr)),
    );
    tx.execute_batch(&format!(
        "DROP TABLE IF EXISTS {table}; CREATE TABLE {table} ({}) STRICT;",
        columns.join(", ")
    ))
    .sql()?;
    let seqs: Vec<i64> = {
        let mut q = tx
            .prepare("SELECT seq FROM entities WHERE kind = ?1 ORDER BY seq")
            .sql()?;
        let seqs = q.query_map([def.kind.as_str()], |r| r.get(0)).sql()?;
        seqs.collect::<Result<_, _>>().sql()?
    };
    let mut kinds = BTreeMap::new();
    kinds.insert(def.kind.to_string(), Some(def.clone()));
    for seq in seqs {
        write_row(tx, seq, known, &mut kinds)?;
    }
    Ok(())
}

fn all_records(conn: &Connection) -> Result<Vec<Event>, StoreError> {
    Ok(read_events(conn, "observed", "1", [])?
        .into_iter()
        .map(|(_, e)| e)
        .collect())
}

fn kind_tables(conn: &Connection) -> Result<Vec<String>, StoreError> {
    let mut q = conn
        .prepare("SELECT name FROM sqlite_schema WHERE type = 'table' AND name LIKE 'kind:%' ORDER BY name")
        .sql()?;
    let names = q.query_map([], |r| r.get(0)).sql()?;
    names.collect::<Result<_, _>>().sql()
}

fn dump(conn: &Connection, table: &str, order: &str) -> Result<Vec<Vec<SqlValue>>, StoreError> {
    let mut q = conn
        .prepare(&format!("SELECT * FROM {} ORDER BY {order}", quote(table)))
        .sql()?;
    let mut rows = vec![
        q.column_names()
            .map(|c| SqlValue::Text(c.to_owned()))
            .collect(),
    ];
    let n = q.column_count();
    let found = q
        .query_map([], |r| (0..n).map(|i| r.get::<_, SqlValue>(i)).collect())
        .sql()?;
    for row in found {
        rows.push(row.sql()?);
    }
    Ok(rows)
}

impl Db {
    /// Store a kind's definition, and make its typed table. The same version stored
    /// again with another definition is refused. The table follows the latest version.
    pub fn put_kind(&self, def: &KindDef, at: Time) -> Result<(), StoreError> {
        for name in def.attributes.keys() {
            if RESERVED.contains(&name.as_str()) || name.starts_with("key:") {
                return refuse(format!(
                    "kind {}: `{name}` is a name the store keeps",
                    def.kind
                ));
            }
        }
        let text = serde_json::to_string(def).sql()?;
        self.tx(|tx| {
            let held: Option<String> = tx
                .query_row(
                    "SELECT definition FROM kinds WHERE kind = ?1 AND version = ?2",
                    params![def.kind.as_str(), def.version],
                    |r| r.get(0),
                )
                .optional()
                .sql()?;
            match held {
                Some(same) if same == text => return Ok(()),
                Some(_) => {
                    return refuse(format!(
                        "kind {} version {} is already stored with another definition",
                        def.kind, def.version
                    ));
                }
                None => {}
            }
            tx.execute(
                "INSERT INTO kinds (kind, version, definition, recorded_at) VALUES (?1, ?2, ?3, ?4)",
                params![def.kind.as_str(), def.version, text, at.0],
            )
            .sql()?;
            let latest = kind_def(tx, def.kind.as_str())?.expect("just stored");
            let known = history(&all_records(tx)?, Time::LATEST, Time::LATEST);
            build_kind(tx, &latest, &known)
        })
    }

    /// Register an entity, or restate it. Its row in its kind's table is computed from
    /// the records that name it.
    pub fn put_entity(&self, entity: &Entity, at: Time) -> Result<(), StoreError> {
        let keys = serde_json::to_string(&entity.keys).sql()?;
        let stated = serde_json::to_string(&entity.stated).sql()?;
        self.tx(|tx| {
            if kind_def(tx, entity.kind.as_str())?.is_none() {
                return refuse(format!("kind {} is not defined", entity.kind));
            }
            let held: Option<(i64, String, String, String)> = tx
                .query_row(
                    "SELECT seq, kind, keys, stated FROM entities WHERE id = ?1",
                    [entity.id.as_str()],
                    |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
                )
                .optional()
                .sql()?;
            match held {
                None => {
                    tx.execute(
                        "INSERT INTO entities (id, kind, version, keys, stated, recorded_at)
                         VALUES (?1, ?2, 1, ?3, ?4, ?5)",
                        params![entity.id.as_str(), entity.kind.as_str(), keys, stated, at.0],
                    )
                    .sql()?;
                }
                Some((_, kind, k, s))
                    if kind == entity.kind.as_str() && k == keys && s == stated =>
                {
                    return Ok(());
                }
                Some((seq, kind, _, _)) => {
                    if kind != entity.kind.as_str() {
                        tx.execute(
                            &format!(
                                "DELETE FROM {} WHERE seq = ?1",
                                quote(&format!("kind:{kind}"))
                            ),
                            [seq],
                        )
                        .sql()?;
                    }
                    tx.execute(
                        "UPDATE entities SET kind = ?2, version = version + 1, keys = ?3,
                                             stated = ?4, recorded_at = ?5
                         WHERE seq = ?1",
                        params![seq, entity.kind.as_str(), keys, stated, at.0],
                    )
                    .sql()?;
                }
            }
            refresh_entities(tx, &BTreeSet::from([entity.id.to_string()]))
        })
    }

    /// Find current records by words, best match first. The words are one phrase.
    pub fn search(&self, words: &str) -> Result<Vec<kernel::nouns::EventId>, StoreError> {
        let phrase = format!("\"{}\"", words.replace('"', "\"\""));
        self.read_sql(|c| {
            let mut q = c.prepare(
                "SELECT o.id FROM search s JOIN observed o ON o.seq = s.rowid
                 WHERE search MATCH ?1 ORDER BY s.rank, o.seq",
            )?;
            let ids = q.query_map([phrase], |r| r.get::<_, String>(0))?;
            ids.map(|id| id.map(kernel::nouns::EventId::new)).collect()
        })
    }

    /// Every projection as it stands.
    pub fn projections(&self) -> Result<Projections, StoreError> {
        let conn = self.lock();
        let mut out = Projections::default();
        out.tables.insert("search".into(), {
            let mut q = conn
                .prepare("SELECT rowid, text FROM search ORDER BY rowid")
                .sql()?;
            let rows = q
                .query_map([], |r| {
                    Ok(vec![r.get::<_, SqlValue>(0)?, r.get::<_, SqlValue>(1)?])
                })
                .sql()?;
            rows.collect::<Result<_, _>>().sql()?
        });
        for table in kind_tables(&conn)? {
            let rows = dump(&conn, &table, "seq")?;
            out.tables.insert(table, rows);
        }
        Ok(out)
    }

    /// Build every projection again from the logs and the stored kinds and entities.
    pub fn rebuild_projections(&self) -> Result<(), StoreError> {
        self.tx(|tx| {
            let numbered = read_events(tx, "observed", "1", [])?;
            tx.execute("DELETE FROM search", []).sql()?;
            let replaced: BTreeSet<&str> = numbered
                .iter()
                .filter_map(|(_, e)| e.supersedes.as_ref().map(|s| s.as_str()))
                .collect();
            for (seq, e) in &numbered {
                if !e.deleted && !replaced.contains(e.id.as_str()) {
                    tx.execute(
                        "INSERT INTO search (rowid, text) VALUES (?1, ?2)",
                        params![seq, text_of(e)],
                    )
                    .sql()?;
                }
            }
            let records: Vec<Event> = numbered.into_iter().map(|(_, e)| e).collect();
            let known = history(&records, Time::LATEST, Time::LATEST);
            let kinds: Vec<String> = {
                let mut q = tx
                    .prepare("SELECT DISTINCT kind FROM kinds ORDER BY kind")
                    .sql()?;
                let kinds = q.query_map([], |r| r.get(0)).sql()?;
                kinds.collect::<Result<_, _>>().sql()?
            };
            for kind in kinds {
                let def = kind_def(tx, &kind)?.expect("a stored kind");
                build_kind(tx, &def, &known)?;
            }
            Ok(())
        })
    }
}
