//! The jobs memory registers on the scheduler (Build 17), through package 1.4's registry.
//!
//! - `consolidate` is checked every 30 minutes and runs only when due: nightly, when
//!   importance has accumulated, or after a large miss. Never per message.
//! - `rebuild-cards` runs monthly: each card is rebuilt and compared with the live one,
//!   and a card that differs is flagged.
//!
//! A job's error says what failed and carries no text from your records.

use schedule::{JobContext, JobModule, JobSpec, Stage, cadence};

use crate::Memory;

pub fn module() -> JobModule {
    JobModule {
        name: "memory",
        jobs: vec![
            JobSpec {
                name: "consolidate",
                every: cadence::EVERY_30_MINUTES,
                stage: Stage::Consolidate,
                run: consolidate,
            },
            JobSpec {
                name: "rebuild-cards",
                every: cadence::MONTHLY,
                stage: Stage::Review,
                run: rebuild_cards,
            },
        ],
    }
}

fn consolidate(ctx: &JobContext<'_>) -> Result<(), String> {
    let memory = Memory::open(ctx.db).map_err(|e| format!("memory: {e}"))?;
    if memory
        .due(ctx.now)
        .map_err(|e| format!("memory: is consolidation due: {e}"))?
        .is_some()
    {
        memory
            .consolidate(ctx.now)
            .map_err(|e| format!("memory: consolidation: {e}"))?;
    }
    Ok(())
}

fn rebuild_cards(ctx: &JobContext<'_>) -> Result<(), String> {
    let memory = Memory::open(ctx.db).map_err(|e| format!("memory: {e}"))?;
    for entity in memory.carded().map_err(|e| format!("memory: {e}"))? {
        memory
            .rebuild(&entity, ctx.now)
            .map_err(|e| format!("memory: rebuilding the card of {entity}: {e}"))?;
    }
    Ok(())
}
