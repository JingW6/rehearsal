//! The kept-by-date forecast for each person (Builds 6 and 7; Done when 1 and 3). Each
//! open item with a date carries its owner's forecast, committed, settled and scored
//! through the kernel's verbs like any other; a moved date voids the old forecast, it
//! does not break it. An item with no date has no forecast and never counts in a kept
//! rate.

mod support;

use commitments::extract::{Extraction, NoPeople};
use commitments::records::Texts;
use commitments::{Commitments, Found, KeptRate, Reader, State, kept};
use judge::Judge;
use kernel::nouns::{EventId, Time, Value};
use kernel::questions::VoidReason;
use proptest::prelude::*;
use scoring::ledger::{Ledger, Status};
use support::*;

/// Store one message and keep what it states.
fn says(
    c: &Commitments<'_>,
    id: &str,
    at: Time,
    from: &str,
    to: &str,
    thread: &str,
    found: &[Found],
) -> Vec<String> {
    let body = found
        .first()
        .map_or("An invented note.".to_owned(), |f| f.sentence.clone());
    let e = message(id, at, MAIL, from, &[to], thread, &body);
    put(c.db(), &e, at);
    let record = record_of(c.db(), &e.id);
    c.apply(
        &record,
        &Extraction {
            found: found.to_vec(),
            label: String::new(),
        },
        &NoPeople,
        at,
    )
    .unwrap()
    .items
}

fn report(due: Option<&str>) -> Found {
    promise(
        "I'll send the report.",
        "send the report",
        "author",
        "recipient",
        due,
        0.9,
    )
}

/// How one of Maya's promises goes.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Goes {
    /// Done before Friday.
    DoneBefore,
    /// Done after Friday, inside the grace.
    DoneAfter,
    /// You let her off.
    Released,
    /// No later record.
    Nothing,
}

fn goes() -> impl Strategy<Value = Goes> {
    prop_oneof![
        Just(Goes::DoneBefore),
        Just(Goes::DoneAfter),
        Just(Goes::Released),
        Just(Goes::Nothing)
    ]
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(24))]

    /// Done when 3: a kept rate never includes an item with no date, however it ends.
    #[test]
    fn a_kept_rate_never_includes_an_item_with_no_date(
        promises in proptest::collection::vec((any::<bool>(), goes()), 1..8),
    ) {
        let folder = Folder::graduated("kept-prop").fast();
        let model = Stored::default();
        let gateway = gateway(folder.db.clone(), &model);
        let texts = Texts { db: &folder.db };
        let rubric = kept::rubric();
        let judge = Judge::new(&gateway, &folder.db, &texts, vec![rubric.clone()]).unwrap();
        let reader = Reader { rubric: &rubric, verdict: &judge };
        let c = folder.commitments();

        let mut ids = Vec::new();
        for (i, (dated, _)) in promises.iter().enumerate() {
            let due = dated.then_some("2026-01-09");
            let at = start().plus(hours(i as i64));
            ids.push(says(&c, &format!("p{i}"), at, MAYA, YOU, &format!("p{i}"), &[report(due)]).remove(0));
        }
        let mut at = t("2026-01-08T09:00:00Z");
        for (i, (_, how)) in promises.iter().enumerate() {
            let (from, to, outcome) = match how {
                Goes::DoneBefore => (MAYA, YOU, "done"),
                Goes::Released => (YOU, MAYA, "released"),
                _ => continue,
            };
            let id = format!("p{i}-then");
            model.judges(&id, outcome);
            at = at.plus(hours(1));
            says(&c, &id, at, from, to, &format!("p{i}"), &[]);
        }
        let mut at = t("2026-01-11T09:00:00Z");
        for (i, (_, how)) in promises.iter().enumerate() {
            if *how == Goes::DoneAfter {
                let id = format!("p{i}-then");
                model.judges(&id, "done");
                at = at.plus(hours(1));
                says(&c, &id, at, MAYA, YOU, &format!("p{i}"), &[]);
            }
        }
        let far = t("2026-02-01T00:00:00Z");
        read_to(&folder, MAIL, far, far);
        c.review(Some(reader), far).unwrap();

        let counted = |f: &dyn Fn(Goes) -> bool| {
            promises.iter().filter(|(dated, how)| *dated && f(*how)).count() as u32
        };
        let expected = KeptRate {
            kept: counted(&|g| g == Goes::DoneBefore),
            of: counted(&|g| g != Goes::Released),
        };
        prop_assert_eq!(c.kept_rate(MAYA, far).unwrap(), expected);
        for (id, (dated, how)) in ids.iter().zip(&promises) {
            let item = c.item(id).unwrap().unwrap();
            prop_assert!(!item.state.live(), "{item:?}");
            if !dated {
                prop_assert_eq!(item.kept, None);
                prop_assert!(kept::question(&item, start()).is_none(), "no forecast without a date");
                prop_assert_ne!(item.state, State::Broken);
            } else if *how == Goes::Nothing {
                prop_assert_eq!(item.state, State::Broken);
            }
        }
    }
}

#[test]
fn the_forecast_is_committed_settled_and_scored_through_the_kernel() {
    let folder = Folder::graduated("kept-forecast");
    let model = Stored::default();
    let gateway = gateway(folder.db.clone(), &model);
    let texts = Texts { db: &folder.db };
    let rubric = kept::rubric();
    let judge = Judge::new(&gateway, &folder.db, &texts, vec![rubric.clone()]).unwrap();
    let reader = Reader {
        rubric: &rubric,
        verdict: &judge,
    };
    let c = folder.commitments();
    let observers = kept::observers(&folder.db);

    let dated = says(
        &c,
        "a1",
        start(),
        MAYA,
        YOU,
        "a",
        &[report(Some("2026-01-09"))],
    )
    .remove(0);
    says(&c, "b1", start(), MAYA, YOU, "b", &[report(None)]);
    let committed = c.commit(&*observers, start().plus(hours(1))).unwrap();
    assert_eq!(
        (committed.live, committed.backtest),
        (1, 0),
        "only the item with a date"
    );
    assert_eq!(
        c.commit(&*observers, start().plus(hours(2))).unwrap().live,
        0,
        "once"
    );

    let rows = Ledger::read(&*folder.db, start().plus(hours(2)))
        .unwrap()
        .rows();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].template.as_str(), kept::TEMPLATE);
    assert_eq!(rows[0].subject.as_str(), MAYA);
    assert_eq!(rows[0].due, t("2026-01-09T23:59:59Z"));
    assert_eq!(rows[0].status, Status::Open);
    let p = c.item(&dated).unwrap().unwrap().p_kept.unwrap();
    assert_eq!(
        rows[0].said,
        kernel::questions::Distribution::Outcomes(
            [("yes".to_owned(), p), ("no".to_owned(), 1.0 - p)].into()
        )
    );

    model.judges("a2", "done");
    let at = t("2026-01-08T09:00:00Z");
    says(&c, "a2", at, MAYA, YOU, "a", &[]);
    c.read(Some(reader), at.plus(hours(1))).unwrap();
    let settled = c.settle(&*observers, at.plus(hours(2))).unwrap();
    assert_eq!((settled.resolved, settled.scored), (1, 1));
    let row = Ledger::read(&*folder.db, at.plus(hours(2)))
        .unwrap()
        .rows()
        .remove(0);
    assert_eq!(row.status, Status::Value(Value::Text("yes".into())));
    assert_eq!(row.cites, vec![EventId::new("a2")]);
    assert!(row.score.is_some());
    assert_eq!(row.baselines.len(), 3, "{:?}", row.baselines);
}

#[test]
fn a_moved_date_voids_the_old_forecast_and_done_by_the_new_one_settles_yes() {
    let folder = Folder::graduated("kept-moved");
    let model = Stored::default();
    let gateway = gateway(folder.db.clone(), &model);
    let texts = Texts { db: &folder.db };
    let rubric = kept::rubric();
    let judge = Judge::new(&gateway, &folder.db, &texts, vec![rubric.clone()]).unwrap();
    let reader = Reader {
        rubric: &rubric,
        verdict: &judge,
    };
    let c = folder.commitments();
    let observers = kept::observers(&folder.db);

    let id = says(
        &c,
        "a1",
        start(),
        MAYA,
        YOU,
        "a",
        &[report(Some("2026-01-09"))],
    )
    .remove(0);
    c.commit(&*observers, start().plus(hours(1))).unwrap();

    // You agree Monday instead.
    let at = t("2026-01-07T09:00:00Z");
    let moved = promise(
        "Monday is fine for the report.",
        "send the report",
        "recipient",
        "author",
        Some("2026-01-12"),
        0.9,
    );
    says(&c, "a2", at, YOU, MAYA, "a", &[moved]);
    let settled = c.settle(&*observers, at.plus(hours(1))).unwrap();
    assert_eq!(settled.voided, 1);
    let old = Ledger::read(&*folder.db, at.plus(hours(1)))
        .unwrap()
        .rows()
        .remove(0);
    assert_eq!(
        old.status,
        Status::Void(VoidReason::Condition("commitments/moved".into()))
    );
    assert_eq!(
        c.commit(&*observers, at.plus(hours(2))).unwrap().live,
        1,
        "a forecast for the new date"
    );

    // Done after the first date, before the new one.
    model.judges("a3", "done");
    let at = t("2026-01-11T09:00:00Z");
    says(&c, "a3", at, MAYA, YOU, "a", &[]);
    c.read(Some(reader), at.plus(hours(1))).unwrap();
    c.settle(&*observers, at.plus(hours(2))).unwrap();
    let rows = Ledger::read(&*folder.db, at.plus(hours(2))).unwrap().rows();
    let new = rows
        .iter()
        .find(|r| r.due == t("2026-01-12T23:59:59Z"))
        .unwrap();
    assert_eq!(
        new.status,
        Status::Value(Value::Text("yes".into())),
        "a moved date is not broken"
    );
    let item = c.item(&id).unwrap().unwrap();
    assert_eq!((item.state, item.kept), (State::Done, Some(true)));
    assert_eq!(
        c.kept_rate(MAYA, at.plus(hours(2))).unwrap(),
        KeptRate { kept: 1, of: 1 }
    );
}
