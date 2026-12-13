//! A run picks up what the history left under way (the contract finding of #31). A
//! behaviour that says `resumes: true` has its latest trigger before the as-of time
//! played again when nothing it emits has followed it; a draw that would put an event
//! before the as-of time is drawn again, because that event did not happen.
//!
//! The toy pump fills 8 times in 10, 1 to 8 hours after a request (uniform). Its world
//! has a request at 09:00 that a fill answered at 12:00.

mod support;

use kernel::engine::{Frame, Run, run_set};
use kernel::nouns::{Choice, ChoiceTemplateId, EntityId, Event, Time};
use kernel::schema::fixtures::{Fixtures, load_fixtures};
use kernel::schema::load_pack;
use support::{edit, t, toy, toy_copy, toy_forms};

/// The toy pack, with the pump's fill behaviour set to resume.
fn resuming(name: &str) -> Fixtures {
    let dir = toy_copy(name);
    edit(
        &dir,
        "behaviours/pump_fill.yaml",
        "on: [_toy/fill_request]",
        "on: [_toy/fill_request]\nresumes: true",
    );
    let pack = load_pack(&dir, &[]).expect("the copy loads");
    load_fixtures(&pack).expect("its fixtures load")
}

/// The toy run's frame, moved to `as_of`.
fn frame(fx: &Fixtures, as_of: &str) -> Frame {
    let mut frame = fx.run.as_ref().expect("a seeded run").frame.clone();
    frame.as_of = t(as_of);
    frame.recorded_at = t(as_of);
    frame
}

/// The pump's choice `template`, as its template writes it.
fn choice(fx: &Fixtures, template: &str) -> Choice {
    let id = ChoiceTemplateId::new(template);
    Choice {
        change: fx.world.schema.choices[&id].change.clone(),
        template: id,
        subject: EntityId::new("pump-1"),
    }
}

fn play(fx: &Fixtures, history: &[Event], frame: &Frame, choice: &Choice, runs: u64) -> Vec<Run> {
    run_set(&fx.world, &toy_forms(), history, frame, choice, runs, 4).expect("the runs play")
}

/// The fills a run produced: when, and how many litres.
fn fills(run: &Run) -> Vec<(Time, f64)> {
    run.events
        .iter()
        .filter(|e| e.kind.as_str() == "_toy/filled")
        .map(|e| (e.at, e.number("litres").expect("litres")))
        .collect()
}

fn share_filled(runs: &[Run]) -> f64 {
    runs.iter().filter(|r| !fills(r).is_empty()).count() as f64 / runs.len() as f64
}

#[test]
fn doing_nothing_carries_a_request_still_open_and_only_for_a_behaviour_that_resumes() {
    let fx = resuming("resume-carry");
    let frame = frame(&fx, "2026-03-02T10:00:00Z");
    let wait = choice(&fx, "_toy/wait");
    let runs = play(&fx, &fx.history(&frame), &frame, &wait, 200);
    // Every start of the 09:00 request lands after 10:00, so 8 runs in 10 fill.
    let share = share_filled(&runs);
    assert!((0.7..=0.9).contains(&share), "{share} of runs filled");
    assert!(
        runs.iter().flat_map(fills).all(|(at, _)| at >= frame.as_of),
        "a carried fill came before the as-of time"
    );
    // The fill reaches the tank it feeds, as an injected one would.
    assert!(
        runs.iter()
            .any(|r| r.events.iter().any(|e| e.kind.as_str() == "_toy/level"))
    );

    // The toy pack as shipped does not resume: the same frame carries nothing.
    let (_, shipped) = toy();
    let runs = play(&shipped, &shipped.history(&frame), &frame, &wait, 200);
    assert!(runs.iter().all(|r| r.events.is_empty()));
}

#[test]
fn a_choice_that_sets_an_input_changes_what_is_carried() {
    let fx = resuming("resume-set");
    let frame = frame(&fx, "2026-03-02T10:00:00Z");
    let history = fx.history(&frame);
    let wait = play(&fx, &history, &frame, &choice(&fx, "_toy/wait"), 100);
    // Boost sets the pump's rate from 12 to 20 litres an hour.
    let boost = play(&fx, &history, &frame, &choice(&fx, "_toy/boost"), 100);
    let mut compared = 0;
    for (w, b) in wait.iter().zip(&boost) {
        let (w, b) = (fills(w), fills(b));
        assert_eq!(w.len(), b.len(), "the same seed starts the pump in both");
        for ((w_at, w_litres), (b_at, b_litres)) in w.iter().zip(&b) {
            assert_eq!(w_at, b_at, "the same seed draws the same delay");
            assert!(
                b_litres > w_litres,
                "{b_litres} after boost, {w_litres} without"
            );
            compared += 1;
        }
    }
    assert!(compared > 50, "only {compared} fills to compare");
}

#[test]
fn a_draw_that_lands_before_the_as_of_time_is_drawn_again() {
    let fx = resuming("resume-redraw");
    let frame = frame(&fx, "2026-03-02T16:00:00Z");
    // Without the 12:00 fill, the 09:00 request is still open at 16:00.
    let mut history = fx.history(&frame);
    history.retain(|e| !matches!(e.id.as_str(), "ev-04" | "ev-05"));
    let runs = play(&fx, &history, &frame, &choice(&fx, "_toy/wait"), 400);
    // Open seven hours on, either the pump never started (0.2) or it starts in its last
    // hour (0.8 × 1/7 = 0.114): it fills in 0.114 / 0.314 = 36% of runs, never 80%
    // (a fill moved up to 16:00) and never 11% (a fill before 16:00 dropped).
    let share = share_filled(&runs);
    assert!((0.28..=0.45).contains(&share), "{share} of runs filled");
    // The form rounds its delay to the second, so 17:00 itself can come up.
    let (start, end) = (frame.as_of, t("2026-03-02T17:00:00Z"));
    for (at, _) in runs.iter().flat_map(fills) {
        assert!(start <= at && at <= end, "a fill at {at}");
    }
}

#[test]
fn nothing_is_carried_once_what_it_emits_has_followed() {
    let fx = resuming("resume-followed");
    // At 13:00 the 09:00 request was answered by the 12:00 fill.
    let frame = frame(&fx, "2026-03-02T13:00:00Z");
    let runs = play(
        &fx,
        &fx.history(&frame),
        &frame,
        &choice(&fx, "_toy/wait"),
        100,
    );
    assert!(runs.iter().all(|r| r.events.is_empty()));
}
