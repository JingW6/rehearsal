//! Builds 2: every property of every specification, on the corrected rules.
//!
//! One test per "fixed" case of `spec/check.py`, with that case's model size and the
//! properties it lists, including the ones no first wording breaks (BoundedTries, Closes,
//! AllScored, ScoresStay, AtMostOneSettles, NudgeGetsScored). Every switch is off.

use spec::*;

macro_rules! corrected {
    ($name:ident, $spec:ident, $config:expr, [$($property:ident),+ $(,)?]) => {
        #[test]
        fn $name() {
            use spec::$spec::{Model, Property, check};
            let properties = [$(Property::$property),+];
            if let Err(found) = check(&$config, &properties, |c| Model::new(c, &[])) {
                panic!("the corrected rules must hold:\n{found}");
            }
        }
    };
}

corrected!(
    server_fixed,
    server,
    server::Config::fixed(),
    [OneServer, NoForeignKill]
);
corrected!(
    sync_fixed,
    sync,
    sync::Config::fixed(),
    [NoLoss, CountedOnce]
);
corrected!(
    hindsight_fixed,
    hindsight,
    hindsight::Config::fixed(),
    [NoHindsight]
);
corrected!(
    settle_fixed,
    settle,
    settle::Config::fixed(),
    [Truthful, Closes]
);
corrected!(
    settle_fixed_late_source,
    settle,
    settle::Config::fixed_late_source(),
    [TruthfulOnceRead, Closes]
);
corrected!(
    evidence_fixed,
    evidence,
    evidence::Config::fixed(),
    [ActiveNeedsThreeRecords, OneStepPerRecord]
);
corrected!(
    revise_fixed,
    revise,
    revise::Config::fixed(),
    [AppliedOncePerEvidence, NoFlap]
);
corrected!(
    nudge_fixed,
    nudge,
    nudge::Config::fixed(),
    [NoSilentExpiry, CheckInBeforeDate, OneSituation]
);
corrected!(
    action_item_fixed,
    action_item,
    action_item::Config::fixed(),
    [CountedOnce, AgreedMoveIsNotBroken, Ends]
);
corrected!(
    budget_fixed,
    budget,
    budget::Config::fixed(),
    [WithinBudget, ReplayFaithful]
);
corrected!(
    erase_fixed,
    erase,
    erase::Config::fixed(),
    [NothingLeft, ReplayHonest, RowsStay, ScoresStay]
);
corrected!(
    trust_fixed,
    trust,
    trust::Config::fixed(),
    [ShownMeansScoredHere, RunsOnlyAllowedCommit]
);
corrected!(
    shadow_fixed,
    shadow,
    shadow::Config::fixed(),
    [SilenceIsScored, ForecastFirst, AllScored]
);
corrected!(
    job_fixed,
    job,
    job::Config::fixed(),
    [NoSilentDrop, BoundedTries, Finishes]
);
corrected!(
    situation_fixed,
    situation,
    situation::Config::fixed(),
    [AtMostOneSettles, NudgeScoredOnce, Ends, NudgeGetsScored]
);
