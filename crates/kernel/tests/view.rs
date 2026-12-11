//! Done when 3: `view` at an as-of time never returns an event dated after it, or stored
//! after the caller's cut.
//! Done when 5: `view` for one entity leaves out an event that no relation carries to it.

mod support;

use std::collections::{BTreeMap, BTreeSet};

use kernel::api::{LogId, Row, Store, view};
use kernel::nouns::{EntityId, Event, EventId, Span, Time, Value};
use proptest::prelude::*;
use support::{MemStore, t, toy};

fn event(id: &str, kind: &str, at: Time, recorded_at: Time, entity: &str, litres: f64) -> Event {
    let mut fields = BTreeMap::new();
    if kind != "_toy/fill_request" {
        fields.insert("litres".to_owned(), Value::Number(litres));
    }
    let mut e = Event::draft(kind, at, vec![EntityId::new(entity)], fields);
    e.id = EventId::new(id);
    e.recorded_at = recorded_at;
    e
}

const KINDS: [&str; 3] = ["_toy/level", "_toy/filled", "_toy/fill_request"];
const ENTITIES: [&str; 3] = ["tank-a", "tank-b", "pump-1"];

proptest! {
    #![proptest_config(ProptestConfig::with_cases(256))]

    #[test]
    fn view_never_returns_an_event_dated_after_as_of_or_stored_after_the_cut(
        raw in prop::collection::vec((0i64..48, 0i64..48, 0usize..3, 0usize..3), 1..40),
        as_of_hour in 0i64..50,
        cut_hour in 0i64..50,
        who in 0usize..3,
    ) {
        let (_pack, fixtures) = toy();
        let base = t("2026-04-01T00:00:00Z");
        let hour = |h: i64| base.plus(Span(h * 3600));
        // Each event is learned of at or after it happens.
        let mut events: Vec<Event> = raw
            .iter()
            .enumerate()
            .map(|(i, (at, lag, kind, entity))| {
                event(&format!("p{i}"), KINDS[*kind], hour(*at), hour(at + lag), ENTITIES[*entity], 10.0)
            })
            .collect();
        events.sort_by_key(|e| e.recorded_at);
        let store = MemStore::new();
        for e in &events {
            store.append(LogId::Observed, e.recorded_at, &[Row::Event(e.clone())], None).unwrap();
        }

        let entity = EntityId::new(ENTITIES[who]);
        let (as_of, cut) = (hour(as_of_hour), hour(cut_hour));
        let seen = view(&store, &fixtures.world, as_of, cut, &entity).unwrap();

        for e in &seen.events {
            prop_assert!(e.at < as_of, "{} is dated {} and the view is as of {}", e.id, e.at, as_of);
            prop_assert!(e.recorded_at <= cut, "{} was stored at {} after the cut {}", e.id, e.recorded_at, cut);
        }
        // Nothing the entity could know is dropped either.
        let shown: BTreeSet<&EventId> = seen.events.iter().map(|e| &e.id).collect();
        for e in &events {
            let carried = e.touches(&entity)
                || (entity.as_str() == "tank-a" && e.touches(&EntityId::new("pump-1")) && e.kind.as_str() == "_toy/filled");
            if e.at < as_of && e.recorded_at <= cut && carried {
                prop_assert!(shown.contains(&e.id), "{} is missing from the view", e.id);
            }
        }
    }
}

#[test]
fn view_leaves_out_an_event_no_relation_carries() {
    let (_pack, fixtures) = toy();
    let store = MemStore::with_events(&fixtures.events);
    let as_of = t("2026-03-04T00:00:00Z");
    let ids = |entity: &str, world: &kernel::engine::World| -> BTreeSet<String> {
        view(&store, world, as_of, as_of, &EntityId::new(entity))
            .unwrap()
            .events
            .iter()
            .map(|e| e.id.to_string())
            .collect()
    };

    // ev-04 is the pump running. Tank A is fed by the pump, and the relation carries it.
    let a = ids("tank-a", &fixtures.world);
    assert!(a.contains("ev-04"), "{a:?}");
    // The relation does not carry requests or breakdowns.
    assert!(
        !a.contains("ev-03") && !a.contains("ev-06") && !a.contains("ev-07"),
        "{a:?}"
    );
    // Tank B has no relation to the pump: it sees only its own reading.
    let b = ids("tank-b", &fixtures.world);
    assert_eq!(b, BTreeSet::from(["ev-02".to_owned()]));
    // A relation is dated: before it holds, nothing travels along it.
    let mut later = fixtures.world.clone();
    later.relations[0].since = t("2026-03-03T00:00:00Z");
    assert!(!ids("tank-a", &later).contains("ev-04"));
    // And what one may read of the other: tank A reads the pump's fill count, tank B cannot.
    let seen = view(
        &store,
        &fixtures.world,
        as_of,
        as_of,
        &EntityId::new("tank-a"),
    )
    .unwrap();
    let pump = seen
        .related
        .get(&EntityId::new("pump-1"))
        .expect("tank A reads the pump");
    assert_eq!(
        pump.keys().map(String::as_str).collect::<Vec<_>>(),
        vec!["fills"]
    );
    assert_eq!(pump["fills"].value, Some(Value::Number(1.0)));
    let seen_b = view(
        &store,
        &fixtures.world,
        as_of,
        as_of,
        &EntityId::new("tank-b"),
    )
    .unwrap();
    assert!(seen_b.related.is_empty());
}
