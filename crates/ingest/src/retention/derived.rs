//! Optional copies made by ingest, memory and the gateway. Use record and
//! episode links, not text matching. A cache key has no record lineage.

use store::rusqlite::{Result, Transaction};

pub(super) fn purge(tx: &Transaction, records: &str, hashes: &str) -> Result<()> {
    if tx.table_exists(None, "ingest_keeps")? {
        tx.execute(
            "DELETE FROM ingest_keeps WHERE record IN (SELECT value FROM json_each(?1))
            OR hash IN (SELECT value FROM json_each(?2))",
            [records, hashes],
        )?;
        for table in ["ingest_lines", "ingest_episodes"] {
            tx.execute(
                &format!("DELETE FROM {table} WHERE record IN (SELECT value FROM json_each(?1))"),
                [records],
            )?;
        }
    }
    if tx.table_exists(None, "gateway_cache")? {
        tx.execute("DELETE FROM gateway_cache", [])?;
    }
    if records == "[]" {
        return Ok(());
    }

    // Temporary tables carry only ids, and live for this repair connection.
    tx.execute_batch(
        "CREATE TEMP TABLE gone(record TEXT PRIMARY KEY);
        CREATE TEMP TABLE claims(belief TEXT PRIMARY KEY);",
    )?;
    tx.execute(
        "INSERT INTO gone SELECT value FROM json_each(?1)",
        [records],
    )?;
    tx.execute_batch(
        "INSERT OR IGNORE INTO claims SELECT b.id FROM beliefs b, json_each(b.evidence) e
        WHERE e.value IN gone;",
    )?;
    if tx.table_exists(None, "memory_lines")? {
        tx.execute_batch("
            CREATE TEMP TABLE episodes AS SELECT DISTINCT episode FROM memory_lines WHERE record IN gone;
            INSERT OR IGNORE INTO claims
                SELECT belief FROM memory_links WHERE record IN gone OR episode IN episodes
                UNION SELECT belief FROM memory_steps WHERE record IN gone
                UNION SELECT belief FROM memory_citations WHERE record IN gone
                UNION SELECT belief FROM memory_outcomes WHERE record IN gone;
            CREATE TEMP TABLE people AS
                SELECT entity FROM memory_people WHERE episode IN episodes
                UNION SELECT about FROM memory_claims WHERE belief IN claims
                UNION SELECT entity FROM memory_goals WHERE record IN gone;
            CREATE TEMP TABLE items AS SELECT 'episode/' || episode FROM episodes
                UNION SELECT belief FROM claims;
            DELETE FROM memory_vectors WHERE item IN items;
            DELETE FROM memory_uses WHERE item IN items;
            DELETE FROM memory_search WHERE item IN items;
            INSERT INTO memory_search(memory_search) VALUES ('optimize');
            DELETE FROM memory_lines WHERE episode IN episodes;
            DELETE FROM memory_people WHERE episode IN episodes;
            DELETE FROM memory_episodes WHERE id IN episodes;
            DELETE FROM memory_goals WHERE record IN gone;
            DELETE FROM memory_cards WHERE entity IN people;
            DELETE FROM memory_proposals WHERE entity IN people;
            DELETE FROM memory_flags WHERE entity IN people;
        ")?;
        for table in [
            "memory_links",
            "memory_steps",
            "memory_outcomes",
            "memory_citations",
            "memory_changes",
            "memory_claims",
        ] {
            tx.execute(&format!("DELETE FROM {table} WHERE belief IN claims"), [])?;
        }
    }
    tx.execute(
        "UPDATE beliefs SET about=NULL, erased=1,
        estimate=CASE WHEN json_type(estimate)='text' THEN '\"\"' ELSE estimate END
        WHERE NOT erased AND id IN claims",
        [],
    )?;
    Ok(())
}
