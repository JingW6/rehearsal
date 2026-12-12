//! The "maybe" list (Builds 3, 4 and 10; Done when 2). Extraction confidence from 0.5
//! to under 0.8, or an unnamed speaker, puts an item in "maybe"; so does a source whose
//! first 50 items are still being measured. An item leaves when you confirm or dismiss
//! it, or after 14 days. A source's items show as open once 8 in 10 of your answers on
//! it are confirmations, and extraction is scored per source from those answers.

mod support;

use commitments::extract::{Extraction, NoPeople};
use commitments::{Commitments, CommitmentsError, Correction, Found, State};
use kernel::nouns::Time;
use proptest::prelude::*;
use support::*;

/// Store one message and keep what it states.
fn says(
    c: &Commitments<'_>,
    id: &str,
    at: Time,
    source: &str,
    from: &str,
    thread: &str,
    found: Found,
) -> Vec<String> {
    let e = message(id, at, source, from, &[YOU], thread, &found.sentence);
    put(c.db(), &e, at);
    let record = record_of(c.db(), &e.id);
    c.apply(
        &record,
        &Extraction {
            found: vec![found],
            label: String::new(),
        },
        &NoPeople,
        at,
    )
    .unwrap()
    .items
}

fn sure(confidence: f64) -> Found {
    promise(
        "I'll send the minutes.",
        "send the minutes",
        "author",
        "recipient",
        Some("2026-01-20"),
        confidence,
    )
}

#[test]
fn confidence_from_half_to_under_eight_tenths_is_maybe_and_above_is_open() {
    let folder = Folder::graduated("maybe-bands");
    let c = folder.commitments();
    let at = start();
    assert!(
        says(&c, "low", at, MAIL, MAYA, "a", sure(0.49)).is_empty(),
        "under 0.5 is no item"
    );
    let half = says(&c, "half", at, MAIL, MAYA, "b", sure(0.5));
    let below = says(&c, "below", at, MAIL, MAYA, "c", sure(0.79));
    let open = says(&c, "open", at, MAIL, MAYA, "d", sure(0.8));
    let state = |ids: &[String]| c.item(&ids[0]).unwrap().unwrap().state;
    assert_eq!(state(&half), State::Maybe);
    assert_eq!(state(&below), State::Maybe);
    assert_eq!(state(&open), State::Open);
}

#[test]
fn an_unnamed_speaker_or_owner_is_maybe_however_sure() {
    let folder = Folder::graduated("maybe-unnamed");
    let c = folder.commitments();
    // A transcript turn of a voice no one named.
    let spoken = says(
        &c,
        "turn-1",
        start(),
        MAIL,
        "Speaker 3",
        "call-1",
        promise(
            "I'll draft the plan.",
            "draft the plan",
            "author",
            "recipient",
            None,
            0.99,
        ),
    );
    // A named author says a voice no one named will do it for you.
    let assigned = says(
        &c,
        "turn-2",
        start(),
        MAIL,
        MAYA,
        "call-1",
        promise(
            "Speaker 2 will send you the figures.",
            "send the figures",
            "speaker 2",
            "recipient",
            None,
            0.99,
        ),
    );
    for id in [&spoken[0], &assigned[0]] {
        let item = c.item(id).unwrap().unwrap();
        assert_eq!(item.state, State::Maybe);
        assert!(item.owner.is_unnamed() || item.unnamed_speaker);
    }
}

#[test]
fn an_item_leaves_maybe_when_you_answer_or_after_14_days() {
    let folder = Folder::graduated("maybe-leaves");
    let c = folder.commitments();
    let at = start();
    let a = says(&c, "a", at, MAIL, MAYA, "a", sure(0.6)).remove(0);
    let b = says(&c, "b", at, MAIL, MAYA, "b", sure(0.6)).remove(0);
    let left = says(&c, "c", at, MAIL, MAYA, "c", sure(0.6)).remove(0);

    let confirmed = c.confirm(&a, None, &NoPeople, at.plus(days(1))).unwrap();
    assert_eq!(
        (confirmed.state, confirmed.answered.as_deref()),
        (State::Open, Some("confirmed"))
    );
    let dismissed = c.dismiss(&b, &NoPeople, at.plus(days(1))).unwrap();
    assert_eq!(dismissed.state, State::Dismissed);

    c.review(None, at.plus(days(14)).plus(kernel::nouns::Span(-1)))
        .unwrap();
    assert_eq!(
        c.item(&left).unwrap().unwrap().state,
        State::Maybe,
        "inside 14 days"
    );
    c.review(None, at.plus(days(14))).unwrap();
    assert_eq!(
        c.item(&left).unwrap().unwrap().state,
        State::Expired,
        "after 14 days"
    );
}

#[test]
fn the_first_50_items_of_a_source_are_maybe_and_it_opens_at_8_in_10_confirmed() {
    let folder = Folder::new("maybe-first");
    let c = folder.commitments();
    let source = "chat";
    let item = |i: i64| {
        let at = start().plus(hours(i));
        says(
            &c,
            &format!("s{i}"),
            at,
            source,
            MAYA,
            &format!("t{i}"),
            sure(0.95),
        )
        .remove(0)
    };
    let mut ids: Vec<String> = (0..20).map(item).collect();
    // Every answer so far a confirmation, but only 20 items: still the first 50.
    let early = start().plus(hours(20));
    for id in &ids[..10] {
        c.confirm(id, None, &NoPeople, early).unwrap();
    }
    ids.extend((21..51).map(item));
    assert_eq!(ids.len(), 50);
    for id in &ids[10..] {
        assert_eq!(
            c.item(id).unwrap().unwrap().state,
            State::Maybe,
            "one of the first 50"
        );
    }
    let later = start().plus(days(3));
    // 10 in 13 confirmed: under 8 in 10.
    for id in &ids[10..13] {
        c.dismiss(id, &NoPeople, later).unwrap();
    }
    let next = says(&c, "s51", later, source, MAYA, "t51", sure(0.95)).remove(0);
    assert_eq!(
        c.item(&next).unwrap().unwrap().state,
        State::Maybe,
        "10 in 13"
    );
    // 12 in 15: 8 in 10.
    for id in &ids[13..15] {
        c.confirm(id, None, &NoPeople, later).unwrap();
    }
    let open = says(&c, "s52", later, source, MAYA, "t52", sure(0.95)).remove(0);
    assert_eq!(
        c.item(&open).unwrap().unwrap().state,
        State::Open,
        "8 in 10"
    );
    // Another source is still measured on its own.
    let other = says(&c, "o1", later, MAIL, MAYA, "o1", sure(0.95)).remove(0);
    assert_eq!(c.item(&other).unwrap().unwrap().state, State::Maybe);

    // Extraction is scored per source from those answers.
    let scores = c.sources().unwrap();
    let chat = scores.iter().find(|s| s.source == source).unwrap();
    assert_eq!(
        (chat.items, chat.answered, chat.confirmed, chat.dismissed),
        (52, 15, 12, 3)
    );
    assert!(chat.shows_open);
    // (0.95 − 1)² for each confirmation and 0.95² for each dismissal.
    let brier = (12.0 * 0.05f64.powi(2) + 3.0 * 0.95f64.powi(2)) / 15.0;
    assert!(
        (chat.brier.unwrap() - brier).abs() < 1e-9,
        "{:?}",
        chat.brier
    );
    let mail = scores.iter().find(|s| s.source == MAIL).unwrap();
    assert_eq!(
        (mail.items, mail.answered, mail.brier, mail.shows_open),
        (1, 0, None, false)
    );
}

/// What can happen to an item from an unnamed speaker, short of you naming its owner.
#[derive(Clone, Debug)]
enum Step {
    /// The voice says it again, as sure as this.
    Again(f64),
    /// The daily pass runs this many hours on.
    Review(i64),
    /// You confirm it without saying who it is.
    Confirm,
    /// You correct its date.
    Date,
}

fn step() -> impl Strategy<Value = Step> {
    prop_oneof![
        (0.5f64..=1.0).prop_map(Step::Again),
        (1i64..=200).prop_map(Step::Review),
        Just(Step::Confirm),
        Just(Step::Date),
    ]
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(32))]

    /// Done when 2: an item from an unnamed speaker never leaves "maybe" by itself. It
    /// is in "maybe" until it expires; nothing but you naming its owner opens it.
    #[test]
    fn an_unnamed_speakers_item_never_leaves_maybe_by_itself(
        confidence in 0.5f64..=1.0,
        steps in proptest::collection::vec(step(), 1..12),
    ) {
        let folder = Folder::graduated("maybe-prop").fast();
        let c = folder.commitments();
        let mut now = start();
        let said = || promise("I'll draft the plan.", "draft the plan", "author", "recipient", Some("2026-02-20"), confidence);
        let id = says(&c, "turn-0", now, MAIL, "Speaker 3", "call-1", said()).remove(0);
        for (n, s) in steps.iter().enumerate() {
            now = now.plus(hours(1));
            match s {
                Step::Again(p) => {
                    let found = Found { confidence: *p, ..said() };
                    says(&c, &format!("turn-{}", n + 1), now, MAIL, "Speaker 3", "call-1", found);
                }
                Step::Review(h) => {
                    now = now.plus(hours(*h));
                    c.review(None, now).unwrap();
                }
                Step::Confirm => {
                    let refused = c.confirm(&id, None, &NoPeople, now);
                    prop_assert!(matches!(refused, Err(CommitmentsError::Refused(_))), "{refused:?}");
                }
                Step::Date => {
                    let fix = Correction { owner: None, due: Some("2026-02-27".into()) };
                    let _ = c.correct(&id, &fix, &NoPeople, now);
                }
            }
            let state = c.item(&id).unwrap().unwrap().state;
            prop_assert!(matches!(state, State::Maybe | State::Expired), "{state:?} after {s:?}");
            prop_assert_eq!(c.all().unwrap().iter().filter(|i| i.thread.as_deref() == Some("call-1")).count(), 1);
        }
    }
}

#[test]
fn naming_the_owner_of_an_unnamed_speakers_item_lets_you_confirm_it() {
    let folder = Folder::graduated("maybe-named");
    let c = folder.commitments();
    let id = says(
        &c,
        "turn-1",
        start(),
        MAIL,
        "Speaker 3",
        "call-1",
        promise(
            "I'll draft the plan.",
            "draft the plan",
            "author",
            "recipient",
            Some("2026-01-20"),
            0.9,
        ),
    )
    .remove(0);
    let named = c
        .confirm(&id, Some(MAYA), &NoPeople, start().plus(hours(1)))
        .unwrap();
    assert_eq!(named.state, State::Open);
    assert_eq!(named.owner.key(), MAYA);
}
