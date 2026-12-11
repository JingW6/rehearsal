//! Episodes and the write path (Builds 1, 12, 13; done when 5): an episode is stored
//! verbatim with its importance; then a model with no tools extracts candidate beliefs,
//! each with evidence pointers, and one of add, update, close or nothing is chosen for
//! each. A candidate with no evidence pointer, or that nothing could contradict, is never
//! stored. Model calls replay the stored responses of `tests/fixtures/extract/maya.json`.

mod support;

use std::sync::Arc;

use kernel::nouns::BeliefState;
use memory::{Memory, MemoryError, Op};
use support::*;

#[test]
fn an_episode_is_stored_verbatim_with_its_importance_and_never_changed() {
    let db = folder("episodes");
    let memory = Memory::open(&db).unwrap();
    let text = "Thanks for telling me early.\n  Send the plan by Monday — not Tuesday.  ";
    let ep = episode(
        "thread/q4",
        "thread/q4",
        &[MAYA],
        vec![
            line("w1", t("2026-11-02T09:00:00Z"), MAYA, text),
            line("w2", t("2026-11-02T09:30:00Z"), "me", "Will do."),
        ],
        0.7,
    );
    let at = t("2026-11-02T10:00:00Z");
    assert!(memory.store_episode(&ep, at).unwrap(), "stored");
    let (held, recorded) = memory.episode("thread/q4").unwrap().unwrap();
    assert_eq!(
        held, ep,
        "every line comes back byte for byte, with its importance"
    );
    assert_eq!(recorded, at);
    // The same episode again is no change; the same id with other text is refused.
    assert!(!memory.store_episode(&ep, at.plus(hours(1))).unwrap());
    let mut edited = ep.clone();
    edited.lines[0].text = "Send the plan by Tuesday.".into();
    assert!(matches!(
        memory.store_episode(&edited, at.plus(hours(1))),
        Err(MemoryError::Refused(_))
    ));
    let mut louder = ep.clone();
    louder.importance = 0.9;
    assert!(matches!(
        memory.store_episode(&louder, at.plus(hours(1))),
        Err(MemoryError::Refused(_))
    ));
    assert_eq!(memory.episode("thread/q4").unwrap().unwrap().0, ep);
    // Importance is a share.
    let mut wrong = note("ep-x", "tx", MAYA, at, "Hello.");
    wrong.importance = 1.5;
    assert!(matches!(
        memory.store_episode(&wrong, at),
        Err(MemoryError::Invalid(_))
    ));
}

#[test]
fn the_write_path_stores_the_episode_then_extracts_with_no_tools_and_keeps_only_candidates_with_evidence()
 {
    let db = Arc::new(folder("write"));
    let model = Stored::from_fixture("maya");
    let gateway = gateway(db.clone(), model.clone());
    let memory = Memory::open(&db).unwrap();
    let ep = episode(
        "thread/w",
        "thread/w",
        &[MAYA],
        vec![
            line(
                "w1",
                t("2026-11-03T09:00:00Z"),
                MAYA,
                "The date is at risk? Send me a written plan today.",
            ),
            line("w2", t("2026-11-03T09:20:00Z"), "me", "On it."),
        ],
        0.6,
    );
    let written = memory
        .write(&gateway, &ep, t("2026-11-03T10:00:00Z"))
        .unwrap();
    assert!(written.stored);
    assert_eq!(memory.episode("thread/w").unwrap().unwrap().0, ep);

    // One call, through the gateway, as an extraction call: one that named a tool would
    // have been refused before it was sent.
    assert_eq!(model.calls().len(), 1);
    let log = gateway.log().unwrap();
    assert_eq!(log.len(), 1);
    assert_eq!(log[0].prompt, "memory.extract@1");
    assert_eq!(log[0].kind, "extraction");
    assert_eq!(log[0].outcome, "stored");
    // The records went in the untrusted block, never in the instructions.
    let prompt = &model.calls()[0].prompt;
    let open = prompt.find("<untrusted_content>").unwrap();
    assert!(prompt.find("written plan today").unwrap() > open);

    // Of five candidates, one is stored: no evidence pointer, a row nothing could
    // contradict, a pointer to a record outside the episode, and a person the episode is
    // not about are each dropped.
    assert_eq!(written.applied.len(), 1, "{:?}", written.dropped);
    assert_eq!(written.applied[0].0, Op::Add);
    assert_eq!(written.dropped.len(), 4);
    let reasons: Vec<&str> = written.dropped.iter().map(|d| d.why.as_str()).collect();
    assert!(reasons.contains(&"no evidence pointer"), "{reasons:?}");
    assert!(
        reasons
            .iter()
            .any(|r| r.starts_with("nothing could contradict it")),
        "{reasons:?}"
    );
    assert!(
        reasons.contains(&"an evidence pointer names no record of this episode"),
        "{reasons:?}"
    );
    assert!(
        reasons.contains(&"the episode is not about person/someone-else"),
        "{reasons:?}"
    );

    let held = memory.beliefs(&e(MAYA), t("2026-11-03T10:00:00Z")).unwrap();
    assert_eq!(held.len(), 1);
    let b = &held[0];
    assert_eq!(b.belief.state, BeliefState::Candidate);
    assert_eq!(b.claim.situation, "a date is at risk");
    assert_eq!(b.support, 1);
    assert_eq!(b.belief.valid_from, t("2026-11-03T09:00:00Z"));
    // Nothing about the other person was stored.
    assert!(
        memory
            .beliefs(&e("person/someone-else"), t("2026-11-04T00:00:00Z"))
            .unwrap()
            .is_empty()
    );
}

#[test]
fn update_adds_evidence_nothing_writes_nothing_and_close_replaces_a_candidate() {
    let db = Arc::new(folder("ops"));
    let model = Stored::from_fixture("maya");
    let gateway = gateway(db.clone(), model);
    let memory = Memory::open(&db).unwrap();
    let w = |id: &str, th: &str, at: &str, text: &str| {
        episode(
            &format!("ep-{id}"),
            th,
            &[MAYA],
            vec![line(id, t(at), MAYA, text)],
            0.5,
        )
    };
    memory
        .write(
            &gateway,
            &w(
                "w1",
                "t1",
                "2026-11-03T09:00:00Z",
                "Date at risk? Written plan today.",
            ),
            t("2026-11-03T10:00:00Z"),
        )
        .unwrap();
    let first = memory.beliefs(&e(MAYA), t("2026-11-03T10:00:00Z")).unwrap()[0].clone();

    // Update: the same claim from another thread adds its record as evidence. The
    // confidence moves only with scores, so no new version is written.
    let written = memory
        .write(
            &gateway,
            &w(
                "w3",
                "t2",
                "2026-11-10T09:00:00Z",
                "Again: plan in writing, today please.",
            ),
            t("2026-11-10T10:00:00Z"),
        )
        .unwrap();
    assert_eq!(written.applied, vec![(Op::Update, first.belief.id.clone())]);
    let now = memory.belief(&first.belief.id).unwrap().unwrap();
    assert_eq!(now.support, 2);
    assert_eq!(now.belief.version, 1);
    assert_eq!(
        memory
            .beliefs(&e(MAYA), t("2026-11-10T10:00:00Z"))
            .unwrap()
            .len(),
        1,
        "nothing wrote nothing"
    );

    // Close: a contradicting claim closes the candidate and opens the new one.
    let written = memory
        .write(
            &gateway,
            &w(
                "w4",
                "t3",
                "2026-11-17T09:00:00Z",
                "Let's leave the risk to Thursday's sync.",
            ),
            t("2026-11-17T10:00:00Z"),
        )
        .unwrap();
    assert_eq!(written.applied.len(), 1);
    assert_eq!(written.applied[0].0, Op::Close);
    let old = memory.belief(&first.belief.id).unwrap().unwrap();
    assert_eq!(old.belief.state, BeliefState::Closed);
    assert_eq!(old.belief.valid_until, Some(t("2026-11-17T09:00:00Z")));
    assert_eq!(
        old.closed_because.as_deref(),
        Some("contradicted by record w4")
    );
    assert_eq!(old.against, 1);
    let open: Vec<_> = memory
        .beliefs(&e(MAYA), t("2026-11-17T10:00:00Z"))
        .unwrap()
        .into_iter()
        .filter(|b| b.belief.state != BeliefState::Closed)
        .collect();
    assert_eq!(open.len(), 1);
    assert_eq!(
        open[0].claim.behaviour,
        "waits for the weekly sync to discuss it"
    );
    // The closed version is kept: close replaces delete.
    assert_eq!(memory.versions(&first.belief.id).unwrap().len(), 2);
}

#[test]
fn close_on_an_active_belief_only_counts_against_it() {
    let db = Arc::new(folder("close-active"));
    let gateway = gateway(db.clone(), Stored::from_fixture("maya"));
    let memory = Memory::open(&db).unwrap();
    let stated = memory
        .state(
            &claim(
                MAYA,
                "Q4 dates come up",
                "checks with Tomas before she answers",
            ),
            t("2026-11-01T09:00:00Z"),
        )
        .unwrap();
    let ep = episode(
        "ep-s1",
        "ts",
        &[MAYA],
        vec![line(
            "s1",
            t("2026-11-05T09:00:00Z"),
            MAYA,
            "Q4: yes, the 19th.",
        )],
        0.5,
    );
    memory
        .write(&gateway, &ep, t("2026-11-05T10:00:00Z"))
        .unwrap();
    // An active belief closes only under 0.20 after 5 scored records, or when you
    // contradict it: one episode counts against it, and the new claim is a candidate.
    let view = memory.belief(&stated).unwrap().unwrap();
    assert_eq!(view.belief.state, BeliefState::Active);
    assert_eq!(view.against, 1);
    let all = memory.beliefs(&e(MAYA), t("2026-11-05T10:00:00Z")).unwrap();
    assert_eq!(all.len(), 2);
    assert!(all.iter().any(|b| b.belief.state == BeliefState::Candidate
        && b.claim.behaviour == "answers at once without checking with anyone"));
}

#[test]
fn a_candidate_with_no_evidence_pointer_is_never_stored() {
    let db = folder("no-evidence");
    let memory = Memory::open(&db).unwrap();
    memory
        .store_episode(
            &note("ep-1", "t1", MAYA, t("2026-11-01T09:00:00Z"), "Fine."),
            t("2026-11-01T09:00:00Z"),
        )
        .unwrap();
    let c = claim(MAYA, "a date is at risk", "asks for the plan in writing");
    assert!(matches!(
        memory.propose(&c, &[], t("2026-11-01T10:00:00Z")),
        Err(MemoryError::Refused(_))
    ));
    // A pointer must name a stored record of an episode about the person.
    assert!(matches!(
        memory.propose(&c, &[r("nowhere")], t("2026-11-01T10:00:00Z")),
        Err(MemoryError::Refused(_))
    ));
    assert!(
        memory
            .beliefs(&e(MAYA), t("2026-11-02T00:00:00Z"))
            .unwrap()
            .is_empty()
    );
    assert!(
        memory
            .propose(&c, &[r("ep-1")], t("2026-11-01T10:00:00Z"))
            .is_ok()
    );
}

#[test]
fn a_claim_nothing_could_contradict_or_that_fits_anyone_is_not_saved() {
    let db = folder("checkable");
    let memory = Memory::open(&db).unwrap();
    let at = t("2026-11-01T09:00:00Z");
    for who in [MAYA, ODILE, TOMAS, IKE, RUNA] {
        let id = format!("ep-{}", who.trim_start_matches("person/"));
        memory
            .store_episode(&note(&id, &id, who, at, "Morning."), at)
            .unwrap();
    }
    let ev = |who: &str| r(&format!("ep-{}", who.trim_start_matches("person/")));
    for (situation, behaviour) in [
        ("", "replies within the hour"),
        ("always", "replies within the hour"),
        ("a date is at risk", "is a perfectionist"),
        ("a date is at risk", "sometimes asks for a plan"),
        ("a date is at risk", ""),
    ] {
        let refused = memory.propose(&claim(MAYA, situation, behaviour), &[ev(MAYA)], at);
        assert!(
            matches!(refused, Err(MemoryError::Refused(_))),
            "{situation:?} / {behaviour:?}"
        );
    }
    // A claim held of most of the people in your data fits anyone: once three others and
    // more than half hold it, it is not saved for a fifth.
    let generic = |who: &str| claim(who, "a message arrives on Monday morning", "replies to it");
    for who in [ODILE, TOMAS, IKE] {
        memory.propose(&generic(who), &[ev(who)], at).unwrap();
    }
    let refused = memory.propose(&generic(RUNA), &[ev(RUNA)], at);
    assert!(
        matches!(refused, Err(MemoryError::Refused(ref why)) if why.contains("fits anyone")),
        "{refused:?}"
    );
    // A specific claim about one person is kept.
    memory
        .propose(
            &claim(MAYA, "a meeting moves twice", "declines the third time"),
            &[ev(MAYA)],
            at,
        )
        .unwrap();
}

#[test]
fn an_update_or_close_never_reaches_a_belief_about_someone_else() {
    let db = Arc::new(folder("other-target"));
    let gateway = gateway(db.clone(), Stored::from_fixture("maya"));
    let memory = Memory::open(&db).unwrap();
    let at = t("2026-11-01T09:00:00Z");
    memory
        .store_episode(&note("ep-o1", "to", ODILE, at, "Harbour office again."), at)
        .unwrap();
    let theirs = memory
        .propose(
            &claim(ODILE, "the harbour office calls", "answers within the hour"),
            &[r("ep-o1")],
            at,
        )
        .unwrap();
    // An episode about both of them; the model names Odile's belief as the target of a
    // claim about Maya.
    let ep = episode(
        "ep-x1",
        "tx",
        &[MAYA, ODILE],
        vec![line(
            "x1",
            t("2026-11-02T09:00:00Z"),
            MAYA,
            "I'll call the harbour office back.",
        )],
        0.4,
    );
    let written = memory
        .write(&gateway, &ep, t("2026-11-02T10:00:00Z"))
        .unwrap();
    assert!(written.applied.is_empty(), "{:?}", written.applied);
    assert_eq!(written.dropped.len(), 1);
    assert_eq!(
        written.dropped[0].why,
        "target n1 is about person/odile, not person/maya"
    );
    assert_eq!(memory.belief(&theirs).unwrap().unwrap().support, 1);
}
