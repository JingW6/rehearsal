//! #61. The caller supplies the same last read across prompt sets. The time check
//! must precede even a cache hit after rollback and reopening the data folder.

mod support;

use std::sync::Arc;

use evals::Refused;
use evals::fidelity::{self, Run, Verdict};
use evals::split::CHECK_EVERY;
use gateway::Gateway;
use kernel::nouns::{EntityId, Span};
use store::Db;
use support::{
    Book, PROMPT, SAMPLES, SEED, ann, buckets, cal, dee, gateway_on, now, persona, registry,
    scratch, world,
};

#[test]
fn prompt_edits_and_rollback_cannot_replay_a_checked_holdout_during_cooldown() {
    let people = [ann(), cal(), dee(299)];
    let w = world(&people);
    let book = Arc::new(Book::for_people(&w, &people, SEED..SEED + SAMPLES as u64));
    let folder = scratch("retest");
    let db = Arc::new(Db::create(&folder).unwrap());
    let mut prompts = registry();
    let original = prompts.pinned(PROMPT).unwrap().clone();
    let g = gateway_on(db.clone(), &book, prompts.clone());
    let buckets = buckets();
    let check = |g: &Gateway, last_checked, now| {
        fidelity::run(&Run {
            cases: &w.cases,
            cards: &w.cards,
            delay_buckets: &buckets,
            persona: &persona(g),
            seed: SEED,
            samples: SAMPLES,
            last_checked,
            now,
        })
    };

    let last = now();
    let report = check(&g, None, last).unwrap();
    let verdict = |name: &str| &report.get(&EntityId::new(name)).unwrap().verdict;
    assert_eq!(verdict("ann"), &Verdict::Passed);
    assert!(matches!(verdict("cal"), Verdict::Failed(_)));
    assert_eq!(verdict("dee"), &Verdict::NotTested);
    let log = g.log().unwrap();
    assert!(log.iter().any(|row| row.outcome == "stored"));
    drop(g);

    let next = last.plus(CHECK_EVERY);
    let refused = |g: &Gateway, at| {
        assert_eq!(
            check(g, Some(last), at).unwrap_err(),
            Refused::CheckedRecently { last, next }
        );
        assert_eq!(g.log().unwrap().len(), log.len(), "no calls or cache hits");
    };
    for version in [2, 3] {
        let mut edit = original.clone();
        edit.version = version;
        edit.instructions
            .push_str(&format!(" Use wording {version}."));
        prompts.add(edit).unwrap();
        prompts.pin(PROMPT, version).unwrap();
        let g = gateway_on(db.clone(), &book, prompts.clone());
        refused(&g, last.plus(Span(i64::from(version))));
    }
    prompts.pin(PROMPT, original.version).unwrap();
    refused(
        &gateway_on(db.clone(), &book, prompts.clone()),
        last.plus(Span(4)),
    );
    drop(db);

    let reopened = Arc::new(Db::open(&folder).unwrap());
    let g = gateway_on(reopened, &book, prompts);
    refused(&g, next.plus(Span(-1)));
}
