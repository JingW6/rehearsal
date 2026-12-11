//! Retrieval (Builds 8, 10, 11; done when 3): limited to an as-of time; the whole card and
//! its active beliefs while they fit the budget; beyond that, full-text and vector search
//! fused by rank, scored by relevance, importance and activation, weighted by source
//! trust. Activation decays. Candidates are never put in a voice prompt.

mod support;

use std::collections::BTreeMap;

use kernel::nouns::{BeliefState, SourceId};
use memory::{Item, Memory, Purpose, Query};
use store::Db;
use support::*;

/// Maya's history: six notes over two months, one belief made active by scores, one
/// candidate, and a card.
fn history(name: &str) -> Db {
    let db = folder(name);
    let memory = Memory::open(&db).unwrap();
    let notes = [
        (
            "n1",
            "2026-09-01T09:00:00Z",
            "The budget review moved to Thursday; bring the burn-down chart.",
        ),
        (
            "n2",
            "2026-09-08T09:00:00Z",
            "Flag it the day you know, even if the plan isn't ready.",
        ),
        (
            "n3",
            "2026-09-15T09:00:00Z",
            "Lunch on Friday? The new ramen place opened.",
        ),
        (
            "n4",
            "2026-09-22T09:00:00Z",
            "Hiring plan: two heads in Q1, one backend, one design.",
        ),
        (
            "n5",
            "2026-10-06T09:00:00Z",
            "The burn-down chart looks better this week.",
        ),
        (
            "n6",
            "2026-10-27T09:00:00Z",
            "Vendor contract renewal is due in December.",
        ),
    ];
    for (i, (id, at, text)) in notes.iter().enumerate() {
        let ep = episode(
            &format!("ep-{id}"),
            &format!("t{}", i % 3),
            &[MAYA],
            vec![line(id, t(at), MAYA, text)],
            0.2 + 0.1 * i as f64,
        );
        memory.store_episode(&ep, t(at)).unwrap();
    }
    let active = memory
        .propose(
            &claim(MAYA, "a date is at risk", "wants to hear it the same day"),
            &[r("n2")],
            t("2026-09-08T10:00:00Z"),
        )
        .unwrap();
    for (rec, th) in [("n1", "t0"), ("n2", "t1"), ("n3", "t2")] {
        memory
            .step(
                &active,
                &outcome(rec, th, t("2026-09-10T09:00:00Z"), 1.0, 0.6),
                t("2026-09-16T09:00:00Z"),
            )
            .unwrap();
    }
    assert_eq!(
        memory.belief(&active).unwrap().unwrap().belief.state,
        BeliefState::Active
    );
    memory
        .propose(
            &claim(MAYA, "lunch comes up", "suggests a new place to try"),
            &[r("n3")],
            t("2026-09-16T10:00:00Z"),
        )
        .unwrap();
    let rows = memory.rows_of(&e(MAYA), t("2026-09-16T10:00:00Z")).unwrap();
    memory
        .write_card(&e(MAYA), rows, "first card", t("2026-09-16T11:00:00Z"))
        .unwrap();
    db
}

fn query(text: &str, as_of: &str, budget: usize, purpose: Purpose) -> Query {
    Query {
        about: e(MAYA),
        text: text.into(),
        as_of: t(as_of),
        budget,
        purpose,
        trust: BTreeMap::new(),
        record_use: false,
    }
}

fn episodes(items: &[Item]) -> Vec<String> {
    items
        .iter()
        .filter_map(|i| match i {
            Item::Episode { id, .. } => Some(id.clone()),
            _ => None,
        })
        .collect()
}

#[test]
fn while_the_card_and_its_active_beliefs_fit_the_budget_all_of_them_are_loaded() {
    let db = history("whole");
    let memory = Memory::open(&db).unwrap();
    let got = memory
        .retrieve(&query(
            "anything",
            "2026-11-01T00:00:00Z",
            4_000,
            Purpose::Voice,
        ))
        .unwrap();
    assert!(got.whole);
    let card = got.card.expect("the card is loaded");
    assert_eq!(card.version, 1);
    // Every active belief is loaded; the candidate is not, and not on the card either.
    let beliefs: Vec<_> = got
        .items
        .iter()
        .filter_map(|i| match i {
            Item::Belief(b) => Some(b),
            _ => None,
        })
        .collect();
    assert_eq!(beliefs.len(), 1);
    assert_eq!(beliefs[0].belief.state, BeliefState::Active);
    assert!(
        card.rows.iter().all(|r| r.state == BeliefState::Active),
        "{card:?}"
    );
    assert!(got.tokens <= 4_000);
}

#[test]
fn beyond_the_budget_full_text_and_vector_search_are_fused_by_rank() {
    let db = history("search");
    let memory = Memory::open(&db).unwrap();
    let got = memory
        .retrieve(&query(
            "burn-down chart",
            "2026-11-01T00:00:00Z",
            30,
            Purpose::Voice,
        ))
        .unwrap();
    assert!(!got.whole);
    assert!(
        got.card.is_none(),
        "the card does not fit, so it is not loaded whole"
    );
    // Both notes that name the chart come first, and nothing else fits.
    let found = episodes(&got.items);
    assert_eq!(found.len(), 2, "{found:?}");
    assert!(
        found.contains(&"ep-n1".to_owned()) && found.contains(&"ep-n5".to_owned()),
        "{found:?}"
    );
    assert!(got.tokens <= 30, "{}", got.tokens);
    // The ranks came from both searches.
    let Item::Episode {
        full_text, vector, ..
    } = &got
        .items
        .iter()
        .find(|i| matches!(i, Item::Episode { .. }))
        .unwrap()
    else {
        unreachable!()
    };
    assert!(full_text.is_some() && vector.is_some());
}

#[test]
fn retrieval_at_an_as_of_time_returns_nothing_recorded_after_it() {
    let db = history("as-of");
    let memory = Memory::open(&db).unwrap();
    let as_of = "2026-09-20T00:00:00Z";
    for budget in [60, 4_000] {
        for purpose in [Purpose::Voice, Purpose::Other] {
            let got = memory
                .retrieve(&query(
                    "burn-down chart hiring vendor lunch",
                    as_of,
                    budget,
                    purpose,
                ))
                .unwrap();
            for item in &got.items {
                let recorded = match item {
                    Item::Episode { recorded_at, .. } => *recorded_at,
                    Item::Belief(b) => b.belief.recorded_at,
                };
                assert!(recorded <= t(as_of), "{item:?} was recorded after {as_of}");
            }
            if let Some(card) = &got.card {
                assert!(card.recorded_at <= t(as_of));
            }
            let found = episodes(&got.items);
            assert!(
                !found
                    .iter()
                    .any(|id| ["ep-n4", "ep-n5", "ep-n6"].contains(&id.as_str())),
                "{found:?}"
            );
        }
    }
    // Before the card was written there is no card, and before the steps the belief was
    // still a candidate, so a voice prompt gets no belief at all.
    let got = memory
        .retrieve(&query(
            "date at risk",
            "2026-09-15T00:00:00Z",
            4_000,
            Purpose::Voice,
        ))
        .unwrap();
    assert!(got.card.is_none());
    assert!(got.items.iter().all(|i| !matches!(i, Item::Belief(_))));
}

#[test]
fn candidates_are_never_put_in_a_voice_prompt() {
    let db = history("voice");
    let memory = Memory::open(&db).unwrap();
    let lunch = "lunch comes up new place to try";
    for budget in [40, 4_000] {
        let got = memory
            .retrieve(&query(
                lunch,
                "2026-11-01T00:00:00Z",
                budget,
                Purpose::Voice,
            ))
            .unwrap();
        for item in &got.items {
            if let Item::Belief(b) = item {
                assert_ne!(b.belief.state, BeliefState::Candidate, "{b:?}");
            }
        }
        // Anything else may see it, labelled as a candidate.
        let got = memory
            .retrieve(&query(
                lunch,
                "2026-11-01T00:00:00Z",
                budget,
                Purpose::Other,
            ))
            .unwrap();
        assert!(
            got.items
                .iter()
                .any(|i| matches!(i, Item::Belief(b) if b.belief.state == BeliefState::Candidate))
        );
    }
}

#[test]
fn activation_rises_with_recent_and_frequent_use_and_decays() {
    let db = history("activation");
    let memory = Memory::open(&db).unwrap();
    // One note names ramen; retrieve it three times, on three days.
    let mut q = query("ramen", "2026-11-01T00:00:00Z", 30, Purpose::Other);
    q.record_use = true;
    for day in [
        "2026-11-01T00:00:00Z",
        "2026-11-02T00:00:00Z",
        "2026-11-03T00:00:00Z",
    ] {
        q.as_of = t(day);
        memory.retrieve(&q).unwrap();
    }
    let act = |at: &str| memory.activation("episode/ep-n3", t(at)).unwrap();
    let soon = act("2026-11-03T01:00:00Z");
    let later = act("2026-12-03T00:00:00Z");
    let none = memory
        .activation("episode/ep-n6", t("2026-11-03T01:00:00Z"))
        .unwrap();
    assert!(soon > later, "activation decays: {soon} then {later}");
    assert!(
        later > none,
        "used beats never used: {later} against {none}"
    );
    // Use before the as-of time only: a backtest at 1 Nov sees no later use.
    assert!(act("2026-10-31T00:00:00Z") == none);
}

#[test]
fn source_trust_weights_what_search_returns() {
    let db = folder("trust");
    let memory = Memory::open(&db).unwrap();
    let at = t("2026-11-01T09:00:00Z");
    let mut forwarded = line(
        "f1",
        at,
        MAYA,
        "Budget freeze starts in January for every team.",
    );
    forwarded.source = SourceId::new("forwards");
    let direct = line(
        "d1",
        at,
        MAYA,
        "Budget freeze starts in January for every team.",
    );
    memory
        .store_episode(&episode("ep-f1", "tf", &[MAYA], vec![forwarded], 0.5), at)
        .unwrap();
    memory
        .store_episode(&episode("ep-d1", "td", &[MAYA], vec![direct], 0.5), at)
        .unwrap();
    let mut q = query(
        "budget freeze January",
        "2026-11-02T00:00:00Z",
        20,
        Purpose::Other,
    );
    q.trust = BTreeMap::from([(SourceId::new("forwards"), 0.2)]);
    let got = memory.retrieve(&q).unwrap();
    assert_eq!(
        episodes(&got.items).first().map(String::as_str),
        Some("ep-d1")
    );
    q.trust = BTreeMap::from([(SourceId::new("mail"), 0.2)]);
    let got = memory.retrieve(&q).unwrap();
    assert_eq!(
        episodes(&got.items).first().map(String::as_str),
        Some("ep-f1")
    );
}
