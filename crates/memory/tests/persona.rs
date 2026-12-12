//! The persona builder (package 3.3, Build 3; done when 3): a card made from the person's
//! own words retrieved for the situation, describing situations and behaviour. A persona
//! prompt never contains a candidate belief, or a record dated after the frame.

mod support;

use std::collections::BTreeMap;

use gateway::{Rule, Settings, SourceSettings};
use kernel::nouns::{BeliefState, SourceId, Time};
use memory::Memory;
use memory::card::Evidence;
use memory::persona::{Persona, Situation};
use proptest::prelude::*;
use store::Db;
use support::*;

fn situation(person: &str, text: &str, frame: Time) -> Situation {
    Situation {
        person: e(person),
        text: text.to_owned(),
        frame,
        budget: 4_000,
        trust: BTreeMap::new(),
    }
}

fn build(db: &Db, s: &Situation) -> Persona {
    Memory::open(db).unwrap().persona(s).unwrap()
}

/// One invented note in a history: who wrote it, the day it was dated, how many days
/// later it was stored.
#[derive(Clone, Debug)]
struct Note {
    mine: bool,
    day: i64,
    lag: i64,
}

/// A belief in a history: stated by you on a day, or proposed from a note of theirs, and
/// perhaps made active by three settled records.
#[derive(Clone, Debug)]
enum Held {
    Stated { day: i64 },
    Candidate { note: usize, day: i64 },
    Activated { notes: [usize; 3], day: i64 },
}

const BASE: &str = "2026-09-01T09:00:00Z";

fn on(day: i64) -> Time {
    t(BASE).plus(days(day))
}

/// A word that marks note `i` in every text it reaches.
fn mark(i: usize) -> String {
    format!("zq{i}x")
}

fn history_strategy() -> impl Strategy<Value = (Vec<Note>, Vec<Held>, i64)> {
    let note =
        (any::<bool>(), 0..60i64, 0..3i64).prop_map(|(mine, day, lag)| Note { mine, day, lag });
    // Half the time the frame falls on a note's own day and hour: the edge of "before".
    (
        prop::collection::vec(note, 3..10),
        5..55i64,
        any::<prop::sample::Index>(),
    )
        .prop_flat_map(|(notes, day, on_note)| {
            let n = notes.len();
            let frame = if day % 2 == 0 {
                notes[on_note.index(n)].day
            } else {
                day
            };
            let held = prop_oneof![
                (0..60i64).prop_map(|day| Held::Stated { day }),
                (0..n, 0..60i64).prop_map(|(note, day)| Held::Candidate { note, day }),
                (prop::array::uniform3(0..n), 0..60i64)
                    .prop_map(|(notes, day)| Held::Activated { notes, day }),
            ];
            (Just(notes), prop::collection::vec(held, 0..5), Just(frame))
        })
}

/// Store a history: each note in its own episode about Maya, then the beliefs. Returns
/// the beliefs that are candidates at the frame, by claim text.
fn store(db: &Db, notes: &[Note], held: &[Held], frame: Time) -> Vec<String> {
    let memory = Memory::open(db).unwrap();
    for (i, n) in notes.iter().enumerate() {
        let who = if n.mine { "me" } else { MAYA };
        let id = format!("n{i}");
        let text = format!("Budget review note {} about the plan.", mark(i));
        let ep = episode(
            &format!("ep-{id}"),
            &format!("t{}", i % 3),
            &[MAYA],
            vec![line(&id, on(n.day), who, &text)],
            0.4,
        );
        memory.store_episode(&ep, on(n.day + n.lag)).unwrap();
    }
    let stored = |i: usize| on(notes[i].day + notes[i].lag);
    // The belief log takes writes in time order: write each belief when its history says,
    // a few seconds apart so its steps never pass the next one.
    let when = |k: usize, h: &Held| {
        let day = match h {
            Held::Stated { day } => on(*day),
            Held::Candidate { note, day } => Time(stored(*note).0.max(on(*day).0)),
            Held::Activated { notes: ns, day } => Time(
                ns.iter()
                    .map(|&i| stored(i).0)
                    .max()
                    .unwrap()
                    .max(on(*day).0),
            ),
        };
        Time(day.0 + 100 * k as i64)
    };
    let mut order: Vec<(Time, usize)> = held
        .iter()
        .enumerate()
        .map(|(k, h)| (when(k, h), k))
        .collect();
    order.sort();
    let mut candidates = Vec::new();
    for (now, k) in order {
        let c = claim(
            MAYA,
            &format!("the budget review slips {k}"),
            &format!("asks for a new date bk{k}y"),
        );
        let id = match &held[k] {
            Held::Stated { .. } => memory.state(&c, now).unwrap(),
            Held::Candidate { note, .. } => {
                memory.propose(&c, &[r(&format!("n{note}"))], now).unwrap()
            }
            Held::Activated { notes: ns, .. } => {
                let id = memory
                    .propose(&c, &[r(&format!("n{}", ns[0]))], now)
                    .unwrap();
                for (j, &i) in ns.iter().enumerate() {
                    memory
                        .step(
                            &id,
                            &outcome(
                                &format!("n{i}"),
                                &format!("t{j}"),
                                on(notes[i].day),
                                1.0,
                                0.6,
                            ),
                            Time(now.0 + j as i64 + 1),
                        )
                        .unwrap();
                }
                id
            }
        };
        let known = memory.belief_known_at(&id, frame).unwrap();
        if known.is_some_and(|v| v.belief.state != BeliefState::Active) {
            candidates.push(format!("bk{k}y"));
        }
    }
    candidates
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 32, ..ProptestConfig::default() })]

    /// Done when 3: whatever the history, the persona built at a frame holds no candidate
    /// belief, no record dated at or after the frame, and no line someone else wrote.
    #[test]
    fn a_persona_never_holds_a_candidate_or_a_record_after_the_frame(
        (notes, held, frame_day) in history_strategy()
    ) {
        let db = folder("persona-prop");
        let frame = on(frame_day);
        let candidates = store(&db, &notes, &held, frame);
        let p = build(&db, &situation(MAYA, "the budget review plan", frame));
        let text = p.text();

        for c in &candidates {
            prop_assert!(!text.contains(c.as_str()), "candidate {c} is in the persona:\n{text}");
        }
        let memory = Memory::open(&db).unwrap();
        for row in &p.rows {
            let v = memory.belief_known_at(&row.belief, frame).unwrap().unwrap();
            prop_assert_eq!(v.belief.state, BeliefState::Active);
            for (record, at) in &row.records {
                prop_assert!(p.drawn_from.iter().any(|e| e.record == *record && e.at == *at));
            }
        }
        for evidence in &p.drawn_from {
            let index = evidence.record.as_str().strip_prefix('n').unwrap().parse::<usize>().unwrap();
            let note = &notes[index];
            prop_assert_eq!(evidence.at, on(note.day));
            prop_assert_eq!(evidence.recorded_at, on(note.day + note.lag));
            prop_assert!(evidence.at < frame && evidence.recorded_at <= frame);
        }
        for (i, n) in notes.iter().enumerate() {
            if n.mine || on(n.day) >= frame || on(n.day + n.lag) > frame {
                prop_assert!(
                    !text.contains(&mark(i)),
                    "note {i} ({n:?}) is in the persona at day {frame_day}:\n{text}"
                );
            }
        }
        for l in &p.words {
            prop_assert_eq!(l.from.as_str(), MAYA);
            prop_assert!(p.drawn_from.iter().any(|e| e.record == l.record && e.at == l.at));
        }
    }
}

/// The card is rows of "when this, they did that", with a count and dates, and lines of
/// the person's own words: never yours, and never a trait.
#[test]
fn a_persona_is_situations_and_their_own_words() {
    let db = folder("persona-words");
    let memory = Memory::open(&db).unwrap();
    let ep = episode(
        "ep-1",
        "t1",
        &[MAYA],
        vec![
            line(
                "m1",
                t("2026-09-02T09:00:00Z"),
                "me",
                "Can the launch date move to Friday?",
            ),
            line(
                "m2",
                t("2026-09-02T11:00:00Z"),
                MAYA,
                "Friday works if legal signs off first.",
            ),
        ],
        0.6,
    );
    memory
        .store_episode(&ep, t("2026-09-02T12:00:00Z"))
        .unwrap();
    memory
        .state(
            &claim(
                MAYA,
                "a launch date moves",
                "agrees once legal has signed off",
            ),
            t("2026-09-03T09:00:00Z"),
        )
        .unwrap();
    let p = build(
        &db,
        &situation(MAYA, "move the launch date", t("2026-09-10T09:00:00Z")),
    );
    let text = p.text();

    assert_eq!(p.rows.len(), 1, "{text}");
    assert!(
        text.contains("When a launch date moves: agrees once legal has signed off (1 for, 0 against, 3 Sep 2026 to 3 Sep 2026)."),
        "{text}"
    );
    assert!(
        text.contains("2 Sep 2026: Friday works if legal signs off first."),
        "{text}"
    );
    assert!(
        !text.contains("Can the launch date move"),
        "your own line is in it:\n{text}"
    );
    assert_eq!(
        p.drawn_from,
        vec![Evidence {
            record: r("m2"),
            at: t("2026-09-02T11:00:00Z"),
            recorded_at: t("2026-09-02T12:00:00Z"),
        }],
        "a stated belief cites no record; the line cites its own"
    );
}

/// Words are retrieved for the situation: with room for one line, the line about the
/// situation goes in and the unrelated one does not.
#[test]
fn words_are_retrieved_for_the_situation() {
    let db = folder("persona-retrieve");
    let memory = Memory::open(&db).unwrap();
    for (id, day, text) in [
        (
            "w1",
            "2026-09-02T09:00:00Z",
            "The vendor contract renewal needs two quotes.",
        ),
        (
            "w2",
            "2026-09-03T09:00:00Z",
            "Lunch on Friday at the ramen place?",
        ),
    ] {
        memory
            .store_episode(&note(id, id, MAYA, t(day), text), t(day))
            .unwrap();
    }
    let mut s = situation(
        MAYA,
        "the vendor contract renewal",
        t("2026-09-10T09:00:00Z"),
    );
    s.budget = 14;
    let p = build(&db, &s);
    let text = p.text();
    assert!(text.contains("two quotes"), "{text}");
    assert!(!text.contains("ramen"), "{text}");
}

/// A persona built for no situation is refused: it is always built for one.
#[test]
fn a_persona_needs_a_situation() {
    let db = folder("persona-none");
    let memory = Memory::open(&db).unwrap();
    assert!(memory.persona(&situation(MAYA, "  ", t(BASE))).is_err());
}

/// The card's label is the strictest rule of what is in it: a line from a source the
/// settings do not name makes it work data.
#[test]
fn a_persona_carries_the_rule_of_its_words() {
    let db = folder("persona-label");
    let memory = Memory::open(&db).unwrap();
    let mut chat = line(
        "c1",
        t("2026-09-02T09:00:00Z"),
        MAYA,
        "Send the draft budget tonight.",
    );
    chat.source = SourceId::new("chat");
    memory
        .store_episode(
            &episode("ep-c", "tc", &[MAYA], vec![chat], 0.5),
            t("2026-09-02T10:00:00Z"),
        )
        .unwrap();
    let p = build(
        &db,
        &situation(MAYA, "the draft budget", t("2026-09-10T09:00:00Z")),
    );
    assert_eq!(p.words.len(), 1);

    let mut settings: Settings = serde_json::from_value(serde_json::json!({
        "endpoints": {}, "personal": "main", "budget": 0.0
    }))
    .unwrap();
    assert_eq!(
        p.label(&settings).rule(),
        Rule::Work,
        "an unnamed source is work data"
    );
    settings.sources.insert(
        SourceId::new("chat"),
        SourceSettings {
            work: false,
            endpoint: None,
        },
    );
    assert_eq!(p.label(&settings).rule(), Rule::Personal);
    assert!(
        p.label(&settings)
            .sources()
            .contains(&SourceId::new("chat"))
    );
}
