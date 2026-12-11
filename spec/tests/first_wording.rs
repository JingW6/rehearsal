//! Done when 1: with the first-wording switch on, each of the 31 property tests finds a
//! counterexample. With it off, each passes.
//!
//! One test per "written" case of `spec/check.py`, named after it. Each test turns on the
//! one switch for the flaw that case shows and expects the search to break the property
//! TLC broke. Then it turns the switch off and expects the same search, on the same model
//! size, to find nothing.

use spec::*;

macro_rules! first_wording {
    ($name:ident, $spec:ident, $config:expr, $flaw:ident, $property:ident) => {
        #[test]
        fn $name() {
            use spec::$spec::{Flaw, Model, Property, check};
            let config = $config;
            let property = [Property::$property];

            let found =
                check(&config, &property, |c| Model::new(c, &[Flaw::$flaw])).expect_err(concat!(
                    "with ",
                    stringify!($flaw),
                    " on, the search must break ",
                    stringify!($property)
                ));
            assert_eq!(found.property, stringify!($property), "{found}");
            println!("{found}");

            if let Err(found) = check(&config, &property, |c| Model::new(c, &[])) {
                panic!(
                    "with the switch off, {} must hold:\n{found}",
                    stringify!($property)
                );
            }
        }
    };
}

first_wording!(
    server_written_one_server,
    server,
    server::Config::written(),
    NoFolderLock,
    OneServer
);
first_wording!(
    server_written_foreign_kill,
    server,
    server::Config::written(),
    DownSignalsPid,
    NoForeignKill
);

first_wording!(
    sync_written_cursor_first,
    sync,
    sync::Config::written_cursor_first(),
    CursorFirst,
    NoLoss
);
first_wording!(
    sync_written_two_routes,
    sync,
    sync::Config::written_two_routes(),
    RouteKey,
    CountedOnce
);

first_wording!(
    hindsight_written,
    hindsight,
    hindsight::Config::written(),
    LatestView,
    NoHindsight
);

first_wording!(
    settle_written,
    settle,
    settle::Config::written(),
    NoWatermark,
    Truthful
);
first_wording!(
    settle_watermark_only_late_source,
    settle,
    settle::Config::written_late_source(),
    NoCorrection,
    TruthfulOnceRead
);

first_wording!(
    evidence_written_activation,
    evidence,
    evidence::Config::written(),
    CountOutcomes,
    ActiveNeedsThreeRecords
);
first_wording!(
    evidence_written_step,
    evidence,
    evidence::Config::written(),
    StepPerOutcome,
    OneStepPerRecord
);

first_wording!(
    revise_written_edit_loop,
    revise,
    revise::Config::written(),
    NoMemo,
    AppliedOncePerEvidence
);
first_wording!(
    revise_written_flap,
    revise,
    revise::Config::written(),
    NoDwell,
    NoFlap
);

first_wording!(
    nudge_written_silent_expiry,
    nudge,
    nudge::Config::written(),
    OverLimitExpires,
    NoSilentExpiry
);
first_wording!(
    nudge_written_late_check_in,
    nudge,
    nudge::Config::written(),
    LateCheckIn,
    CheckInBeforeDate
);
first_wording!(
    nudge_written_duplicate,
    nudge,
    nudge::Config::written(),
    DuplicateSituation,
    OneSituation
);

first_wording!(
    action_item_written_double_count,
    action_item,
    action_item::Config::written(),
    ItemPerMention,
    CountedOnce
);
first_wording!(
    action_item_written_agreed_move,
    action_item,
    action_item::Config::written(),
    MovedIsNotAnOutcome,
    AgreedMoveIsNotBroken
);
first_wording!(
    action_item_written_never_ends,
    action_item,
    action_item::Config::written(),
    NoEnd,
    Ends
);

first_wording!(
    budget_written_overspend,
    budget,
    budget::Config::written_overspend(),
    CheckThenSpend,
    WithinBudget
);
first_wording!(
    budget_written_replay,
    budget,
    budget::Config::written_replay(),
    LastResponseWins,
    ReplayFaithful
);

first_wording!(
    erase_written_append_only,
    erase,
    erase::Config::written(),
    AppendOnly,
    NothingLeft
);
first_wording!(
    erase_written_delete_rows_vanish,
    erase,
    erase::Config::written(),
    DeleteRows,
    RowsStay
);
first_wording!(
    erase_written_delete_copies_remain,
    erase,
    erase::Config::written(),
    CopiesRemain,
    NothingLeft
);
first_wording!(
    erase_written_delete_replay,
    erase,
    erase::Config::written(),
    RunsStayReplayable,
    ReplayHonest
);

first_wording!(
    trust_written_tier,
    trust,
    trust::Config::written(),
    BadgeFollowsPack,
    ShownMeansScoredHere
);
first_wording!(
    trust_written_code_allow,
    trust,
    trust::Config::written(),
    AllowFollowsPack,
    RunsOnlyAllowedCommit
);

first_wording!(
    shadow_written_silence_unscored,
    shadow,
    shadow::Config::written(),
    OpenOnReply,
    SilenceIsScored
);
first_wording!(
    shadow_written_after_the_answer,
    shadow,
    shadow::Config::written(),
    OpenOnReply,
    ForecastFirst
);

first_wording!(
    job_written_silent_drop,
    job,
    job::Config::written(),
    DropFailed,
    NoSilentDrop
);
first_wording!(
    job_written_never_finishes,
    job,
    job::Config::written(),
    NoResume,
    Finishes
);

first_wording!(
    situation_written_never_ends,
    situation,
    situation::Config::written(),
    NothingAtDeadline,
    Ends
);
first_wording!(
    situation_written_scored_twice,
    situation,
    situation::Config::written(),
    ScoredOnEveryClose,
    NudgeScoredOnce
);
