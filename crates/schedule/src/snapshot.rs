//! The daily snapshot (design §15, "Losing the one file"): a local copy of the database,
//! seven kept, made by the store. The one scheduled job this package registers.

use crate::cadence;
use crate::registry::{JobContext, JobModule, JobSpec, Stage};

pub const NAME: &str = "snapshot";

/// The server shell's job module: the snapshot, daily.
pub fn module() -> JobModule {
    JobModule {
        name: "server",
        jobs: vec![JobSpec {
            name: NAME,
            every: cadence::DAILY,
            stage: Stage::Upkeep,
            run,
        }],
    }
}

fn run(ctx: &JobContext<'_>) -> Result<(), String> {
    ctx.db.snapshot(ctx.now).map(|_| ()).map_err(|e| e.0)
}
