//! The archive mark lives in the store. Its companion tables hold the current
//! pin and the question keys. Past scores always stay in the ledger.
use anyhow::Result;
use kernel::{
    ledger::{ObserverKey, SetupKey},
    nouns::Time,
    schema::{Pack, Schema, checks::Tier},
};
use scoring::{ledger::Ledger, observe::reply_key, select};
use store::{Db, rusqlite::params};

const TABLES: &str = "
CREATE TABLE IF NOT EXISTS pack_pins (
 pack TEXT PRIMARY KEY REFERENCES pack_installs(pack),
 content_hash TEXT NOT NULL, version TEXT NOT NULL, kernel TEXT NOT NULL,
 tier INTEGER NOT NULL, adds TEXT NOT NULL,
 has_code INTEGER NOT NULL, code_allowed INTEGER NOT NULL DEFAULT 0
) STRICT;
CREATE TABLE IF NOT EXISTS pack_badges (
 pack TEXT NOT NULL REFERENCES pack_pins(pack), template TEXT NOT NULL,
 setup TEXT NOT NULL, tier INTEGER NOT NULL,
 PRIMARY KEY (pack, template)
) STRICT;";

pub fn init(db: &Db) -> Result<()> {
    db.write_sql(|tx| tx.execute_batch(TABLES))?;
    Ok(())
}

pub fn pinned(db: &Db, name: &str) -> Result<bool> {
    Ok(db.read_sql(|c| {
        c.query_row(
            "SELECT EXISTS(SELECT 1 FROM pack_pins WHERE pack=?)",
            [name],
            |r| r.get(0),
        )
    })?)
}

struct Badge {
    pack: String,
    template: String,
    setup: String,
    tier: u8,
}

pub struct Pin {
    pub name: String,
    pub hash: String,
    version: String,
    kernel: String,
    tier: u8,
    adds: String,
    code: bool,
    badges: Vec<Badge>,
}

fn earned(ledger: &Ledger, setup: &str) -> u8 {
    match select::badge(ledger, setup) {
        Some(select::Tier::Calibrated) => 4,
        Some(select::Tier::Scored) => 3,
        None => 2,
    }
}

fn ledger(db: &Db) -> Result<Ledger> {
    // No template can have earned a badge while the entire ledger is
    // below the scoring threshold.
    if !db.read_sql(|c| {
        c.query_row(
            "SELECT EXISTS(SELECT 1 FROM scores LIMIT 1 OFFSET ?)",
            [select::SCORED_AFTER as i64 - 1],
            |r| r.get::<_, bool>(0),
        )
    })? {
        return Ok(Ledger::default());
    }
    Ok(Ledger::read(db, Time::LATEST)?)
}

fn has_code(pack: &Pack) -> bool {
    pack.manifest
        .code
        .as_deref()
        .is_some_and(|s| !matches!(s.trim(), "" | "none" | "[]"))
}

impl Pin {
    pub fn new(
        db: &Db,
        pack: &Pack,
        hash: String,
        tier: Tier,
        schema: &Schema,
        loaded: &[Pack],
    ) -> Result<Self> {
        let tier = if tier == Tier::Runs { 2 } else { 1 };
        let m = &pack.manifest;
        let mut observers = vec![reply_key()];
        for r in loaded
            .iter()
            .flat_map(|p| judge::rubric::load(&p.dir).unwrap_or_default())
        {
            observers.push(ObserverKey {
                observer: r.rubric,
                version: r.version.to_string(),
                reads: std::iter::once(r.reads).chain(r.asked).collect(),
            });
        }
        let ledger = ledger(db)?;
        let mut badges = vec![];
        // Follow the same event dependencies as scoring. A form upgrade
        // can change a question in a different pack without changing its pin.
        for owner in loaded {
            for (q, template) in &owner.schema.questions {
                // A code observer is keyed by its component's content hash, so its
                // forecasts start unscored and a new component starts a new track record
                // (6.2). It reads what it declares, or every event type. This never
                // registers an observer with the scoring loop.
                if has_code(owner)
                    && let Some(name) = &template.observer
                    && !observers.iter().any(|o| &o.observer == name)
                {
                    observers.push(wasm_host::observer_key(
                        owner.manifest.code.as_deref(),
                        &owner.manifest.pack,
                        name,
                        schema.event_types.keys().cloned(),
                    ));
                }
                let key = SetupKey::for_template(schema, q, &observers, None, None)
                    .map_err(anyhow::Error::msg)?
                    .digest();
                let badge = earned(&ledger, &key);
                badges.push(Badge {
                    pack: owner.manifest.pack.clone(),
                    template: q.to_string(),
                    setup: key,
                    tier: badge,
                });
            }
        }
        let kinds = pack
            .schema
            .kinds
            .keys()
            .filter_map(|id| id.as_str().split_once('/').map(|(_, name)| name))
            .collect::<Vec<_>>()
            .join(", ");
        let mut adds = vec![];
        if !kinds.is_empty() {
            adds.push(kinds);
        }
        for (count, label) in [
            (pack.schema.questions.len(), "question"),
            (pack.schema.behaviours.len(), "behaviour"),
            (pack.schema.choices.len(), "choice"),
        ] {
            if count > 0 {
                adds.push(format!(
                    "{count} {label}{}",
                    if count == 1 { "" } else { "s" }
                ));
            }
        }
        if let Some(list) = &m.adds {
            for (name, ids) in &list.others {
                if !ids.is_empty() {
                    let label = if ids.len() == 1 {
                        name.strip_suffix('s').unwrap_or(name)
                    } else {
                        name
                    };
                    adds.push(format!("{} {label}", ids.len()));
                }
            }
        }
        Ok(Self {
            name: m.pack.clone(),
            hash,
            version: m.version.clone(),
            kernel: m.kernel.clone(),
            tier,
            adds: adds.join(" · "),
            code: has_code(pack),
            badges,
        })
    }

    pub fn save(&self, db: &Db, activate: bool) -> Result<()> {
        db.write_sql(|tx| {
            tx.execute(
                "INSERT OR IGNORE INTO pack_installs(pack) VALUES (?)",
                [&self.name],
            )?;
            if activate {
                tx.execute(
                    "UPDATE pack_installs SET archived_at=NULL WHERE pack=?",
                    [&self.name],
                )?;
            }
            tx.execute(
                "INSERT INTO pack_pins(pack,content_hash,version,kernel,tier,adds,has_code)
                 VALUES (?,?,?,?,?,?,?) ON CONFLICT(pack) DO UPDATE SET
                 code_allowed = CASE WHEN content_hash=excluded.content_hash THEN code_allowed ELSE 0 END,
                 content_hash=excluded.content_hash, version=excluded.version, kernel=excluded.kernel,
                 tier=excluded.tier, adds=excluded.adds, has_code=excluded.has_code",
                params![self.name,self.hash,self.version,self.kernel,self.tier,self.adds,self.code],
            )?;
            tx.execute("DELETE FROM pack_badges WHERE pack=?", [&self.name])?;
            let mut save = tx.prepare(
                "INSERT INTO pack_badges(pack,template,setup,tier)
                 SELECT pack, ?, ?, CASE WHEN tier=1 THEN 1 ELSE ? END FROM pack_pins WHERE pack=?
                 ON CONFLICT(pack,template) DO UPDATE SET setup=excluded.setup, tier=excluded.tier
                 WHERE setup<>excluded.setup OR tier<>excluded.tier"
            )?;
            for badge in &self.badges {
                save.execute(params![badge.template,badge.setup,badge.tier,badge.pack])?;
            }
            Ok(())
        })?;
        Ok(())
    }
}

pub struct Summary {
    pub name: String,
    pub version: String,
    pub detail: String,
    pub tier: u8,
}

pub fn list(db: &Db, schema: &Schema) -> Result<Vec<Summary>> {
    init(db)?;
    let ledger = ledger(db)?;
    let mut items = db.write_sql(|tx| {
        let mut keys = tx.prepare(
            "SELECT b.pack, b.template, b.setup, b.tier FROM pack_badges b
             JOIN pack_pins p USING(pack) WHERE p.tier=2"
        )?;
        let mut rows = keys.query([])?;
        while let Some(row) = rows.next()? {
            let key: String = row.get(2)?;
            let tier = earned(&ledger, &key);
            if tier != row.get::<_, u8>(3)? {
                tx.execute(
                    "UPDATE pack_badges SET tier=? WHERE pack=? AND template=?",
                    params![tier, row.get::<_, String>(0)?, row.get::<_, String>(1)?],
                )?;
            }
        }
        let mut pins = tx.prepare(
            "SELECT p.pack, p.version, p.adds, p.has_code, p.code_allowed, i.archived_at IS NOT NULL,
                    coalesce(min(b.tier),p.tier)
             FROM pack_pins p JOIN pack_installs i USING(pack)
             LEFT JOIN pack_badges b USING(pack) GROUP BY p.pack ORDER BY p.pack"
        )?;
        pins.query_map([], |r| {
            let mut detail: String = r.get(2)?;
            if !detail.is_empty() {
                detail.push_str(" · ");
            }
            detail.push_str(if !r.get::<_,bool>(3)? {
                "data only"
            } else if r.get(4)? {
                "code allowed"
            } else {
                "code off"
            });
            if r.get(5)? {
                detail.push_str(" · archived");
            }
            Ok(Summary { name:r.get(0)?, version:r.get(1)?, detail, tier:r.get(6)? })
        })?.collect::<Result<Vec<_>,_>>()
    })?;
    let loose: Vec<_> = schema
        .kinds
        .keys()
        .filter_map(|k| k.as_str().strip_prefix("yours/"))
        .collect();
    if !loose.is_empty() {
        items.push(Summary {
            name: "yours".into(),
            version: String::new(),
            detail: format!("{} · data only", loose.join(", ")),
            tier: 1,
        });
    }
    Ok(items)
}
