//! Tie strength per pair of people (package 3.3, Build 6): from recency, the age of the
//! tie, the words exchanged and mutual contacts. Never from a count of messages.

mod support;

use memory::Memory;
use memory::persona::Tie;
use store::Db;
use support::*;

/// An episode about `about`, one line per `(record, day, author, words)`.
fn exchange(db: &Db, id: &str, about: &[&str], lines: &[(&str, &str, &str, usize)]) {
    let lines: Vec<_> = lines
        .iter()
        .map(|(record, at, from, n)| line(record, t(at), from, &"word ".repeat(*n)))
        .collect();
    let stored = lines.iter().map(|l| l.at).max().unwrap();
    Memory::open(db)
        .unwrap()
        .store_episode(&episode(id, id, about, lines, 0.4), stored)
        .unwrap();
}

fn tie(db: &Db, a: &str, b: &str, at: &str) -> Tie {
    Memory::open(db).unwrap().tie(a, b, t(at)).unwrap()
}

const AT: &str = "2026-10-01T09:00:00Z";

#[test]
fn people_who_never_exchanged_words_have_no_tie() {
    let db = folder("tie-none");
    exchange(
        &db,
        "e1",
        &[MAYA],
        &[("a", "2026-09-01T09:00:00Z", MAYA, 40)],
    );
    let x = tie(&db, MAYA, TOMAS, AT);
    assert_eq!((x.strength, x.days_since, x.words), (0.0, None, 0));
    assert!(Memory::open(&db).unwrap().tie(MAYA, MAYA, t(AT)).is_err());
}

#[test]
fn a_recent_exchange_is_a_stronger_tie_than_the_same_one_long_ago() {
    let db = folder("tie-recency");
    exchange(
        &db,
        "e1",
        &[MAYA],
        &[
            ("a", "2026-09-01T09:00:00Z", "me", 50),
            ("b", "2026-09-02T09:00:00Z", MAYA, 50),
        ],
    );
    let soon = tie(&db, "me", MAYA, "2026-09-05T09:00:00Z");
    let later = tie(&db, "me", MAYA, "2026-12-05T09:00:00Z");
    assert!(soon.strength > later.strength, "{soon:?} {later:?}");
    assert_eq!(soon.words, 100);
}

#[test]
fn more_words_exchanged_make_a_stronger_tie() {
    let few = folder("tie-few");
    let many = folder("tie-many");
    for (db, n) in [(&few, 20), (&many, 900)] {
        exchange(
            db,
            "e1",
            &[MAYA],
            &[
                ("a", "2026-09-01T09:00:00Z", "me", n),
                ("b", "2026-09-20T09:00:00Z", MAYA, n),
            ],
        );
    }
    assert!(tie(&many, "me", MAYA, AT).strength > tie(&few, "me", MAYA, AT).strength);
}

/// The same words over the same dates, in two messages or in ten, make the same tie.
#[test]
fn the_number_of_messages_does_not_count() {
    let two = folder("tie-two");
    exchange(
        &two,
        "e1",
        &[MAYA],
        &[
            ("a", "2026-09-01T09:00:00Z", "me", 300),
            ("b", "2026-09-20T09:00:00Z", MAYA, 300),
        ],
    );
    let ten = folder("tie-ten");
    let days = [
        "2026-09-01T09:00:00Z",
        "2026-09-03T09:00:00Z",
        "2026-09-05T09:00:00Z",
        "2026-09-07T09:00:00Z",
        "2026-09-09T09:00:00Z",
        "2026-09-11T09:00:00Z",
        "2026-09-13T09:00:00Z",
        "2026-09-15T09:00:00Z",
        "2026-09-17T09:00:00Z",
        "2026-09-20T09:00:00Z",
    ];
    let records: Vec<String> = (0..10).map(|i| format!("m{i}")).collect();
    let lines: Vec<(&str, &str, &str, usize)> = (0..10)
        .map(|i| {
            (
                records[i].as_str(),
                days[i],
                if i % 2 == 0 { "me" } else { MAYA },
                60,
            )
        })
        .collect();
    exchange(&ten, "e1", &[MAYA], &lines);
    let (a, b) = (tie(&two, "me", MAYA, AT), tie(&ten, "me", MAYA, AT));
    assert_eq!(a.words, b.words);
    assert_eq!(a.strength, b.strength, "{a:?} {b:?}");
}

#[test]
fn a_tie_is_the_same_both_ways() {
    let db = folder("tie-both");
    exchange(
        &db,
        "e1",
        &[MAYA, TOMAS],
        &[
            ("a", "2026-09-01T09:00:00Z", MAYA, 70),
            ("b", "2026-09-04T09:00:00Z", TOMAS, 30),
        ],
    );
    let (ab, ba) = (tie(&db, MAYA, TOMAS, AT), tie(&db, TOMAS, MAYA, AT));
    assert_eq!(ab.strength, ba.strength);
    assert!(ab.strength > 0.0);
}

/// Words dated at or after the as-of time, or stored after it, are not read.
#[test]
fn nothing_after_the_as_of_time_counts() {
    let db = folder("tie-after");
    exchange(
        &db,
        "e1",
        &[MAYA],
        &[("a", "2026-09-01T09:00:00Z", MAYA, 40)],
    );
    let before = tie(&db, "me", MAYA, AT);
    exchange(
        &db,
        "e2",
        &[MAYA],
        &[("b", "2026-10-02T09:00:00Z", MAYA, 900)],
    );
    let memory = Memory::open(&db).unwrap();
    let late = episode(
        "e3",
        "e3",
        &[MAYA],
        vec![line(
            "c",
            t("2026-09-15T09:00:00Z"),
            MAYA,
            &"word ".repeat(900),
        )],
        0.4,
    );
    memory
        .store_episode(&late, t("2026-10-05T09:00:00Z"))
        .unwrap();
    assert_eq!(tie(&db, "me", MAYA, AT), before);
    assert!(tie(&db, "me", MAYA, "2026-10-06T09:00:00Z").words > before.words);
}

#[test]
fn contacts_they_share_make_a_stronger_tie() {
    let alone = folder("tie-alone");
    let shared = folder("tie-shared");
    for db in [&alone, &shared] {
        exchange(
            db,
            "e1",
            &[MAYA, TOMAS],
            &[
                ("a", "2026-09-01T09:00:00Z", MAYA, 50),
                ("b", "2026-09-02T09:00:00Z", TOMAS, 50),
            ],
        );
    }
    for (i, third) in [ODILE, IKE].iter().enumerate() {
        exchange(
            &shared,
            &format!("m{i}"),
            &[MAYA, third],
            &[(&format!("ma{i}"), "2026-09-05T09:00:00Z", MAYA, 10)],
        );
        exchange(
            &shared,
            &format!("t{i}"),
            &[TOMAS, third],
            &[(&format!("ta{i}"), "2026-09-05T09:00:00Z", TOMAS, 10)],
        );
    }
    let (a, b) = (tie(&alone, MAYA, TOMAS, AT), tie(&shared, MAYA, TOMAS, AT));
    assert_eq!((a.mutual, b.mutual), (0, 2));
    assert_eq!(
        a.words, b.words,
        "words with others are not words with each other"
    );
    assert!(b.strength > a.strength);
}
