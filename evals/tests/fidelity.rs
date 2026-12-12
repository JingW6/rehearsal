//! Builds 2 to 6 and the four "Done when" sentences: the per-person fidelity test, the
//! variance check, the persona-swap check and the pass rule, on invented people whose
//! persona replies are stored, replayed through the gateway.

mod support;

use std::sync::Arc;

use evals::Refused;
use evals::fidelity::{
    self, Fidelity, MIN_GAIN, MIN_REPLIES, MIN_SPREAD, Report, Run, Shortfall, Spread, Swap,
    Verdict, judge,
};
use evals::fidelity::{Case, Outcome};
use evals::persona::{Ask, Evidence, Persona};
use evals::split::Split;
use gateway::Gateway;
use kernel::nouns::{EntityId, EventId, Span};
use scoring::ledger::{BASELINES, GLOBAL_BASE_RATE, LAST_OUTCOME, PAST_FREQUENCY};
use stats::resample::Interval;
use support::{
    Book, SAMPLES, SEED, Who, World, ann, ben, buckets, cal, dee, gateway, now, persona, world,
};

fn seeds() -> std::ops::Range<u64> {
    SEED..SEED + SAMPLES as u64
}

/// A world, its stored replies for every card in it, and a gateway over them.
fn setup(people: &[Who]) -> (World, Arc<Book>, Gateway) {
    let w = world(people);
    let book = Arc::new(Book::for_people(&w, people, seeds()));
    let g = gateway(&book);
    (w, book, g)
}

fn run(w: &World, g: &Gateway) -> Result<Report, Refused> {
    run_seeded(w, g, SEED)
}

fn run_seeded(w: &World, g: &Gateway, seed: u64) -> Result<Report, Refused> {
    run_with(w, &persona(g), seed)
}

fn run_with(w: &World, p: &dyn Persona, seed: u64) -> Result<Report, Refused> {
    let buckets = buckets();
    fidelity::run(&Run {
        cases: &w.cases,
        cards: &w.cards,
        delay_buckets: &buckets,
        persona: p,
        seed,
        samples: SAMPLES,
        last_checked: None,
        now: now(),
    })
}

fn of<'r>(report: &'r Report, name: &str) -> &'r Fidelity {
    report
        .get(&EntityId::new(name))
        .expect("a result for this person")
}

fn shortfalls(f: &Fidelity) -> Vec<Shortfall> {
    match &f.verdict {
        Verdict::Failed(why) => why.clone(),
        other => panic!("{} did not fail: {other:?}", f.person),
    }
}

// ---------------------------------------------------------------------------
// Done when 1: a planted signal passes; with the cards swapped between people it fails.

#[test]
fn a_planted_signal_passes_and_fails_with_the_cards_swapped() {
    let (mut w, _book, g) = setup(&[ann(), ben()]);
    let report = run(&w, &g).unwrap();
    for name in ["ann", "ben"] {
        let f = of(&report, name);
        assert_eq!(f.verdict, Verdict::Passed, "{name}: {:#?}", f.numbers);
    }

    w.swap_cards("ann", "ben");
    let report = run(&w, &g).unwrap();
    for (name, other) in [("ann", "ben"), ("ben", "ann")] {
        let why = shortfalls(of(&report, name));
        assert!(why.contains(&Shortfall::Gain), "{name}: {why:?}");
        assert!(
            why.contains(&Shortfall::Swap(EntityId::new(other))),
            "{name}: the card now held by {other} predicts {name} better: {why:?}"
        );
    }
}

// ---------------------------------------------------------------------------
// Done when 2: a record dated after the split, placed on the training side, refuses.

#[test]
fn a_record_after_the_split_on_the_training_side_makes_the_harness_refuse() {
    let (mut w, book, g) = setup(&[ann()]);
    let ann_cases: Vec<_> = w.cases_of("ann").into_iter().cloned().collect();
    let cut = Split::new(ann_cases).unwrap().check_from();

    // A record dated just before Ann's cut may be on the training side.
    let before = cut.plus(Span(-1));
    let card = w.card_mut("ann");
    card.recorded_at = before;
    card.drawn_from.push(Evidence {
        record: EventId::new("ann-late"),
        at: before,
        recorded_at: before,
    });
    assert!(run(&w, &g).is_ok());

    // One dated at the cut may not.
    w.card_mut("ann").drawn_from.last_mut().unwrap().at = cut;
    let asked = book.asked().len();
    assert_eq!(
        run(&w, &g).unwrap_err(),
        Refused::Leak {
            record: "ann-late".into(),
            at: cut,
            cut,
        }
    );
    assert_eq!(
        book.asked().len(),
        asked,
        "a refused run asks the model nothing"
    );
}

struct NeverAsk;

impl Persona for NeverAsk {
    fn stances(&self, _: &[Ask]) -> Result<Vec<Option<u8>>, String> {
        panic!("the whole run must be checked before the first persona call");
    }
}

#[test]
fn a_backfill_on_the_own_card_or_an_untested_swap_control_refuses_the_run() {
    let mut w = world(&[ann(), dee(299)]);
    let cut = Split::new(w.cases_of("ann")).unwrap().check_from();
    for who in ["ann", "dee"] {
        for recorded_at in [cut, cut.plus(Span(1))] {
            w.card_mut(who).drawn_from.push(Evidence {
                record: EventId::new("backfill"),
                at: cut.plus(Span(-86_400)),
                recorded_at,
            });
            assert_eq!(
                run_with(&w, &NeverAsk, SEED),
                Err(Refused::Unavailable {
                    item: "record backfill".into(),
                    recorded_at,
                    cut,
                })
            );
            w.card_mut(who).drawn_from.pop();
        }
    }
}

#[test]
fn every_card_version_must_predate_the_earliest_test_even_with_only_old_sources() {
    let mut w = world(&[ann(), ben(), dee(299)]);
    let ann_cut = Split::new(w.cases_of("ann")).unwrap().check_from();
    let ben_cut = Split::new(w.cases_of("ben")).unwrap().check_from();
    assert_ne!(ann_cut, ben_cut);
    let cut = ann_cut.min(ben_cut);
    for who in ["ann", "ben", "dee"] {
        for recorded_at in [cut, cut.plus(Span(1))] {
            w.card_mut(who).recorded_at = recorded_at;
            assert_eq!(
                run_with(&w, &NeverAsk, SEED),
                Err(Refused::Unavailable {
                    item: format!("card for {who}"),
                    recorded_at,
                    cut,
                })
            );
            w.card_mut(who).recorded_at = cut.plus(Span(-1));
        }
    }
}

#[test]
fn a_run_reads_the_newest_twenty_percent_monthly_at_most() {
    let (w, book, g) = setup(&[ann(), ben()]);
    let p = persona(&g);
    let buckets = buckets();
    let at = |last: Option<kernel::nouns::Time>| {
        fidelity::run(&Run {
            cases: &w.cases,
            cards: &w.cards,
            delay_buckets: &buckets,
            persona: &p,
            seed: SEED,
            samples: SAMPLES,
            last_checked: last,
            now: now(),
        })
    };
    let last = now().plus(Span(-29 * 86_400));
    assert!(matches!(
        at(Some(last)),
        Err(Refused::CheckedRecently { .. })
    ));
    assert!(
        book.asked().is_empty(),
        "a refused run asks the model nothing"
    );
    assert!(at(Some(now().plus(Span(-30 * 86_400)))).is_ok());
}

// ---------------------------------------------------------------------------
// Done when 3: the same split and seed give the same result twice.

#[test]
fn the_same_split_and_seed_give_the_same_result_twice() {
    let people = [ann(), cal()];
    let (w, book, g) = setup(&people);
    let first = run(&w, &g).unwrap();
    // Again on the same gateway, where every reply is now in the cache, and on a new data
    // folder, where every reply is fetched again.
    assert_eq!(run(&w, &g).unwrap(), first);
    assert_eq!(run(&w, &gateway(&book)).unwrap(), first);
    // And the world built again from nothing, handed over in another order.
    let mut again = world(&people);
    again.cases.reverse();
    again.cards.reverse();
    assert_eq!(run(&again, &gateway(&book)).unwrap(), first);
}

// ---------------------------------------------------------------------------
// Done when 4: one person with a planted signal passes, one without fails.

#[test]
fn the_person_with_a_planted_signal_passes_and_the_one_without_fails() {
    let (w, _book, g) = setup(&[ann(), cal()]);
    let report = run(&w, &g).unwrap();
    assert_eq!(of(&report, "ann").verdict, Verdict::Passed);
    let cal = of(&report, "cal");
    let why = shortfalls(cal);
    assert!(why.contains(&Shortfall::Gain), "{why:?}");
    let n = cal.numbers.as_ref().unwrap();
    assert!(n.gain.estimate < MIN_GAIN, "{:?}", n.gain);
}

// ---------------------------------------------------------------------------
// Build 2: predict the last 20% (silence, delay bucket, stance out of five) and score
// against the three baselines.

#[test]
fn the_last_twenty_percent_is_predicted_and_scored_beside_three_baselines() {
    let (w, _book, g) = setup(&[ann(), ben()]);
    let report = run(&w, &g).unwrap();
    let f = of(&report, "ann");
    let n = f.numbers.as_ref().unwrap();

    let mine: Vec<_> = w.cases_of("ann").into_iter().cloned().collect();
    let total = mine.len();
    let split = Split::new(mine).unwrap();
    let last = split.check(None, now()).unwrap();
    assert_eq!(n.check_from, split.check_from());
    assert_eq!(n.cases, last.len());
    assert!(
        (total / 5 - 1..=total / 5 + 1).contains(&n.cases),
        "about the last 20%"
    );
    let replied = last.iter().filter(|c| c.replied()).count();
    assert_eq!(n.silence.forecasts, last.len(), "silence on every case");
    assert_eq!(n.delay.forecasts, replied, "delay on every reply");
    assert_eq!(n.stance.forecasts, replied, "stance on every reply");

    for (name, s) in [
        ("silence", &n.silence),
        ("delay", &n.delay),
        ("stance", &n.stance),
    ] {
        let named: Vec<&str> = s.baselines.keys().map(String::as_str).collect();
        let mut want = BASELINES.to_vec();
        want.sort();
        assert_eq!(
            named, want,
            "{name}: the three baselines, on the same forecasts"
        );
    }
    // Silence is planted on the hour and the load, so the timing layer fitted on the
    // first 80% beats every baseline; so does the persona on stance.
    assert!(n.silence.beats_baselines, "{:?}", n.silence);
    assert!(n.stance.beats_baselines, "{:?}", n.stance);
    // Stance accuracy against the past-frequency baseline's commonest stance.
    assert!(n.accuracy > 0.75 && n.baseline_accuracy < 0.5, "{n:#?}");
    assert!((n.gain.estimate - (n.accuracy - n.baseline_accuracy)).abs() < 1e-12);
}

/// The stance baselines worked out here from the world, by their definitions: outcomes
/// of messages known before this one was sent, each stance counted once more than it
/// happened; the last outcome carried forward, or even when there is none; and the
/// past frequency's commonest stance, the lowest of those tied.
#[test]
fn the_stance_baselines_read_only_what_was_known_before_each_message() {
    let (w, _book, g) = setup(&[ann(), ben()]);
    let report = run(&w, &g).unwrap();
    let n = of(&report, "ann").numbers.as_ref().unwrap();

    let stance = |c: &Case| match c.outcome {
        Outcome::Reply { stance, .. } => Some(stance as usize),
        Outcome::Silence => None,
    };
    // Half the squared error summed over the five stances (issue #58).
    let brier = |p: &[f64; 5], s: usize| -> f64 {
        (1..=5)
            .map(|k| (p[k - 1] - f64::from(u8::from(k == s))).powi(2))
            .sum::<f64>()
            / 2.0
    };
    let laplace = |seen: &[usize]| -> [f64; 5] {
        let total = seen.len() as f64 + 5.0;
        std::array::from_fn(|k| (seen.iter().filter(|s| **s == k + 1).count() as f64 + 1.0) / total)
    };
    let mine: Vec<Case> = w.cases_of("ann").into_iter().cloned().collect();
    let split = Split::new(mine).unwrap();
    let (mut sums, mut hits, mut count) = ([0.0; 3], 0.0, 0.0);
    for c in split.check(None, now()).unwrap() {
        let Some(found) = stance(c) else { continue };
        let before: Vec<&Case> = w.cases.iter().filter(|x| x.known_at < c.at).collect();
        let all: Vec<usize> = before.iter().filter_map(|x| stance(x)).collect();
        let mut own: Vec<&&Case> = before.iter().filter(|x| x.person == c.person).collect();
        own.sort_by_key(|x| (x.at, x.id.clone()));
        let own_stances: Vec<usize> = own.iter().filter_map(|x| stance(x)).collect();
        let last = match own_stances.last() {
            Some(l) => std::array::from_fn(|k| f64::from(u8::from(k + 1 == *l))),
            None => [0.2; 5],
        };
        let past = laplace(&own_stances);
        sums[0] += brier(&laplace(&all), found);
        sums[1] += brier(&past, found);
        sums[2] += brier(&last, found);
        let top = past.iter().copied().fold(0.0, f64::max);
        hits += f64::from(u8::from(
            past.iter().position(|p| *p == top) == Some(found - 1),
        ));
        count += 1.0;
    }
    let close = |a: f64, b: f64| (a - b).abs() < 1e-12;
    let b = &n.stance.baselines;
    assert_eq!(n.stance.forecasts as f64, count);
    assert!(close(b[GLOBAL_BASE_RATE], sums[0] / count), "{b:?}");
    assert!(close(b[PAST_FREQUENCY], sums[1] / count), "{b:?}");
    assert!(close(b[LAST_OUTCOME], sums[2] / count), "{b:?}");
    assert!(close(n.baseline_accuracy, hits / count));
}

// ---------------------------------------------------------------------------
// Build 3: the variance check.

#[test]
fn the_spread_of_simulated_replies_must_be_at_least_seventy_percent_of_the_real_spread() {
    // Real stances 1 and 5, half each: spread 2.
    let real: Vec<u8> = [1, 5].repeat(10);
    assert_eq!(Spread::of(&real, &[3; 20]).simulated, 0.0);
    assert!(!Spread::of(&real, &[3; 20]).holds());
    // 2 and 4, half each: spread 1, half the real one.
    assert!(!Spread::of(&real, &[2, 4].repeat(10)).holds());
    // A spread of exactly 70%: 1.4 = 0.7 × 2.
    let at_bar = Spread {
        real: 2.0,
        simulated: 1.4,
    };
    assert!(at_bar.holds());
    assert!(
        !Spread {
            real: 2.0,
            simulated: 1.399
        }
        .holds()
    );
    assert_eq!(MIN_SPREAD, 0.7);
    // Its own spread passes.
    let s = Spread::of(&real, &real);
    assert_eq!((s.real, s.simulated, s.holds()), (2.0, 2.0, true));
}

#[test]
fn a_persona_that_says_the_same_thing_every_time_fails_the_variance_check() {
    // Cal's stances spread over all five; his card says 3, and the persona says 3 most
    // of the time.
    let (w, _book, g) = setup(&[ann(), cal()]);
    let report = run(&w, &g).unwrap();
    let cal = of(&report, "cal");
    let n = cal.numbers.as_ref().unwrap();
    assert!(n.spread.ratio() < MIN_SPREAD, "{:?}", n.spread);
    assert!(shortfalls(cal).contains(&Shortfall::Spread));
    let ann = of(&report, "ann").numbers.as_ref().unwrap();
    assert!(ann.spread.holds(), "{:?}", ann.spread);
}

// ---------------------------------------------------------------------------
// Build 4: the persona-swap check.

#[test]
fn every_other_card_predicts_this_person_worse() {
    let (w, _book, g) = setup(&[ann(), ben(), cal()]);
    let report = run(&w, &g).unwrap();
    let n = of(&report, "ann").numbers.as_ref().unwrap();
    let swapped: Vec<&str> = n.swaps.iter().map(|s| s.card_of.as_str()).collect();
    assert_eq!(swapped, ["ben", "cal"]);
    for s in &n.swaps {
        assert_eq!(s.own, n.stance.model, "the same score as the own card's");
        assert!(s.worse(), "{s:?}");
    }
}

#[test]
fn with_no_other_card_to_swap_in_the_check_cannot_hold() {
    let (w, _book, g) = setup(&[ann()]);
    let report = run(&w, &g).unwrap();
    assert_eq!(
        shortfalls(of(&report, "ann")),
        [Shortfall::NoCardToSwap],
        "everything else holds"
    );
}

// ---------------------------------------------------------------------------
// Build 5: the pass rule, judged for each person.

fn gain(estimate: f64, low: f64) -> Interval {
    Interval {
        low,
        estimate,
        high: estimate + 0.1,
    }
}

fn spread_ok() -> Spread {
    Spread {
        real: 1.0,
        simulated: 0.9,
    }
}

fn swap(card_of: &str, own: f64, swapped: f64) -> Swap {
    Swap {
        card_of: EntityId::new(card_of),
        own,
        swapped,
    }
}

#[test]
fn the_pass_rule() {
    let swaps = [swap("ben", 0.3, 0.5), swap("cal", 0.3, 0.4)];
    // Five points, with an interval clear of zero, the spread and the swap: a pass.
    assert_eq!(
        judge(&gain(0.05, 0.01), &spread_ok(), &swaps),
        Verdict::Passed
    );
    assert_eq!(MIN_GAIN, 0.05);
    // Under five points.
    assert_eq!(
        judge(&gain(0.0499, 0.01), &spread_ok(), &swaps),
        Verdict::Failed(vec![Shortfall::Gain])
    );
    // An interval that reaches zero.
    assert_eq!(
        judge(&gain(0.2, 0.0), &spread_ok(), &swaps),
        Verdict::Failed(vec![Shortfall::GainInterval])
    );
    // The spread under 70%.
    let narrow = Spread {
        real: 1.0,
        simulated: 0.6,
    };
    assert_eq!(
        judge(&gain(0.2, 0.1), &narrow, &swaps),
        Verdict::Failed(vec![Shortfall::Spread])
    );
    // One swap that scores no worse.
    let tie = [swap("ben", 0.3, 0.5), swap("cal", 0.3, 0.3)];
    assert_eq!(
        judge(&gain(0.2, 0.1), &spread_ok(), &tie),
        Verdict::Failed(vec![Shortfall::Swap(EntityId::new("cal"))])
    );
    // Every shortfall at once, in order.
    assert_eq!(
        judge(&gain(0.0, -0.1), &narrow, &[]),
        Verdict::Failed(vec![
            Shortfall::Gain,
            Shortfall::GainInterval,
            Shortfall::Spread,
            Shortfall::NoCardToSwap,
        ])
    );
}

#[test]
fn a_person_with_fewer_than_300_replies_is_not_tested() {
    assert_eq!(MIN_REPLIES, 300);
    let people = [ann(), dee(299)];
    let (w, book, g) = setup(&people);
    let report = run(&w, &g).unwrap();
    let d = of(&report, "dee");
    assert_eq!(
        (d.replies, &d.verdict, &d.numbers),
        (299, &Verdict::NotTested, &None)
    );
    assert!(
        book.asked()
            .iter()
            .all(|call| !call.prompt.contains("record=\"dee-")),
        "no persona call is made about a person who is not tested"
    );
    assert_eq!(of(&report, "ann").verdict, Verdict::Passed);

    let people = [ann(), dee(300)];
    let (w, _book, g) = setup(&people);
    let report = run(&w, &g).unwrap();
    let d = of(&report, "dee");
    assert_eq!(d.replies, 300);
    assert_ne!(d.verdict, Verdict::NotTested);
    assert!(d.numbers.is_some());
}

// ---------------------------------------------------------------------------
// Build 6: the harness holds code, never data; model replies replay stored responses.

#[test]
fn held_out_answers_change_scores_but_neither_gateway_calls_nor_cache_keys() {
    let (mut w, book, g) = setup(&[ann()]);
    let first = run(&w, &g).unwrap();
    let calls = book.asked();
    let keys = |g: &Gateway| {
        g.log()
            .unwrap()
            .into_iter()
            .map(|r| r.key)
            .collect::<Vec<_>>()
    };
    let original_keys = keys(&g);
    let scores = |report: &Report| of(report, "ann").numbers.as_ref().unwrap().stance.clone();
    let cut = Split::new(w.cases_of("ann")).unwrap().check_from();

    // Keep every stimulus fixed. Change both the details of a reply and whether
    // another message got a reply at all, staying above the eligibility threshold.
    let mut replies = w.cases.iter_mut().filter(|c| c.at >= cut && c.replied());
    let changed = replies.next().unwrap();
    if let Outcome::Reply { delay, stance } = &mut changed.outcome {
        *delay = if delay == "later" {
            "within_hour"
        } else {
            "later"
        }
        .into();
        *stance = *stance % 5 + 1;
    }
    changed.known_at = now();
    replies.next().unwrap().outcome = Outcome::Silence;

    let fresh = gateway(&book);
    let second = run(&w, &fresh).unwrap();
    assert_eq!(scores(&second).forecasts, scores(&first).forecasts - 1);
    let again = book.asked();
    assert_eq!(again.len(), 2 * calls.len());
    assert_eq!(&again[calls.len()..], &calls);
    assert_eq!(keys(&fresh), original_keys);
    assert_eq!(run(&w, &g).unwrap(), second);
    assert_eq!(book.asked().len(), again.len());
    assert!(
        g.log().unwrap()[original_keys.len()..]
            .iter()
            .all(|r| r.outcome == "hit")
    );
}

#[test]
fn model_replies_come_only_from_stored_responses() {
    let (w, book, g) = setup(&[ann(), ben()]);
    let first = run(&w, &g).unwrap();
    let log = g.log().unwrap();
    assert!(!log.is_empty());
    assert!(
        log.iter()
            .all(|r| r.prompt == "fidelity/stance@1" && r.kind == "persona"),
        "every call is the pinned persona prompt"
    );
    let n = |r: &&gateway::LogRow| r.outcome.as_str() == "stored";
    let stored = log.iter().filter(n).count();
    assert_eq!(
        stored,
        book.asked().len(),
        "each call answered from a stored reply"
    );
    assert_eq!(of(&first, "ann").numbers.as_ref().unwrap().failed, 0);

    // A second run is answered from the gateway's cache, and asks the model nothing.
    let asked = book.asked().len();
    assert_eq!(run(&w, &g).unwrap(), first);
    assert_eq!(book.asked().len(), asked);
    let again = &g.log().unwrap()[log.len()..];
    assert!(!again.is_empty() && again.iter().all(|r| r.outcome == "hit"));

    // A seed with nothing stored: every call fails, is counted, and nothing passes.
    let other = run_seeded(&w, &gateway(&book), SEED + 1_000).unwrap();
    let ann = of(&other, "ann");
    let n = ann.numbers.as_ref().unwrap();
    assert_eq!(n.failed, n.cases * SAMPLES * 2, "own card and one swap");
    assert_ne!(ann.verdict, Verdict::Passed);
}

#[test]
fn the_harness_holds_code_never_data() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut stack = vec![root.to_path_buf()];
    let mut found = Vec::new();
    while let Some(dir) = stack.pop() {
        for entry in std::fs::read_dir(&dir).unwrap() {
            let path = entry.unwrap().path();
            let rel = path
                .strip_prefix(root)
                .unwrap()
                .to_string_lossy()
                .into_owned();
            if path.is_dir() {
                if rel != "target" {
                    stack.push(path);
                }
                continue;
            }
            let code = rel.ends_with(".rs") || rel == "Cargo.toml" || rel == "README.md";
            if !code {
                found.push(rel);
            }
        }
    }
    assert!(
        found.is_empty(),
        "files that are not code in evals/: {found:?}"
    );
}
