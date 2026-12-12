//! The fidelity job, registered on the scheduler through package 1.4's registry (Builds
//! 1, 6 and 8): every 30 minutes, after sync and settle, it observes the set-up in effect,
//! queues a test for each person tested first who needs one, and checks those whose
//! newest fifth may be read. Each check is a run set on the job table, one seed per person.
//!
//! What it reads comes from a [`Wire`]. [`Unwired`] wires nothing: no set-up is in effect,
//! nothing is read, and every gate stays closed.
//!
//! The job's error says what failed and carries no text from your records.

use schedule::{JobContext, JobModule, JobSpec, Stage, cadence};
use store::Db;

use super::{Fidelity, Inputs};

/// What the fidelity job is wired to.
pub trait Wire {
    /// What the job reads, or `None` while nothing is wired.
    fn inputs(db: &Db) -> Option<Box<dyn Inputs + '_>>;
}

/// No set-up, no persona: the gate stays closed for everyone.
pub struct Unwired;

impl Wire for Unwired {
    fn inputs(_: &Db) -> Option<Box<dyn Inputs + '_>> {
        None
    }
}

pub fn module<W: Wire>() -> JobModule {
    JobModule {
        name: "fidelity",
        jobs: vec![JobSpec {
            name: "fidelity",
            every: cadence::EVERY_30_MINUTES,
            stage: Stage::Review,
            run: run::<W>,
        }],
    }
}

fn run<W: Wire>(ctx: &JobContext<'_>) -> Result<(), String> {
    let Some(inputs) = W::inputs(ctx.db) else {
        return Ok(());
    };
    Fidelity::open(ctx.db)
        .and_then(|f| f.tick(inputs.as_ref(), ctx.now))
        .map_err(|e| format!("fidelity: {e}"))?;
    Ok(())
}
