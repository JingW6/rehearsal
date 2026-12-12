//! The job commitments registers on the scheduler, through package 1.4's registry: the
//! daily pass over live items. It reads later records by rule and ends items whose time
//! is up. The app has no model gateway yet, so this pass has no judge: an item only the
//! judge could read ends unobserved, never broken.
//!
//! A job's error says what failed and carries no text from your records.

use schedule::{JobContext, JobModule, JobSpec, Stage, cadence};

use crate::Commitments;

pub fn module() -> JobModule {
    JobModule {
        name: "commitments",
        jobs: vec![JobSpec {
            name: "review-items",
            every: cadence::DAILY,
            stage: Stage::Review,
            run: review,
        }],
    }
}

fn review(ctx: &JobContext<'_>) -> Result<(), String> {
    let c = Commitments::open(ctx.db).map_err(|e| format!("commitments: {e}"))?;
    c.catch_up(&crate::extract::NoPeople, ctx.now)
        .map_err(|e| format!("commitments: applying your actions: {e}"))?;
    c.review(None, ctx.now)
        .map_err(|e| format!("commitments: the daily review: {e}"))?;
    Ok(())
}
