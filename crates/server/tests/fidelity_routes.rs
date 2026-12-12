//! The fidelity gate over real HTTP (package 3.5, Builds 3 and 5): `GET /fidelity/{person}`
//! answers with learn's one decision, under the set-up the wire has in effect, and
//! `GET /fidelity` lists each person's verdict, numbers and what a test waits for. Persona
//! replies are stored and replayed: no test reaches a model.

mod support;

#[path = "../../learn/tests/fidelity_support/mod.rs"]
mod fidelity_support;

use std::sync::{Arc, OnceLock};

use fidelity_support::{Fixture, ann, cal, prompts, t0};
use learn::fidelity::job::{Unwired, Wire};
use learn::fidelity::{Fidelity, Inputs};
use schedule::ManualClock;
use serde_json::Value;
use store::Db;
use support::{folder, get, options, start};

static WIRED: OnceLock<Fixture> = OnceLock::new();

/// The stored-replies fixture, as the app would wire its set-up and persona.
struct Wired;

impl Wire for Wired {
    fn inputs(_: &Db) -> Option<Box<dyn Inputs + '_>> {
        Some(Box::new(WIRED.get().expect("the fixture is set")))
    }
}

fn json(code: u16, body: &str) -> Value {
    assert_eq!(code, 200, "{body}");
    serde_json::from_str(body).unwrap()
}

fn person<'a>(listed: &'a Value, name: &str) -> &'a Value {
    listed["people"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["person"] == name)
        .unwrap_or_else(|| panic!("{name} is listed: {listed}"))
}

#[test]
fn the_gate_on_each_person_is_asked_through_the_server() {
    let people = [ann(340), cal(340)];
    WIRED
        .set(Fixture::new(&people, &people, prompts("A")))
        .ok()
        .unwrap();
    let fx = WIRED.get().unwrap();

    // The job ran once in this folder: Ann passed under A, and Cal failed.
    let root = folder("fidelity-routes");
    {
        let db = Db::open(&root).unwrap();
        Fidelity::open(&db).unwrap().tick(fx, t0()).unwrap();
    }
    let clock = Arc::new(ManualClock::new(t0()));
    let running = start(options(&root, &clock).routes(vec![
        server::core_routes(),
        server::fidelity_routes::routes::<Wired>(),
    ]));
    let file = running.info().clone();

    let (code, body) = get(&file, "/fidelity/ann");
    let gate = json(code, &body);
    assert_eq!(gate["open"], true, "{gate}");
    assert_eq!(gate["activation"], 1, "{gate}");
    assert_eq!(gate["status"]["verdict"], "passed", "{gate}");

    let (code, body) = get(&file, "/fidelity/cal");
    let gate = json(code, &body);
    assert_eq!(gate["open"], false, "{gate}");
    assert_eq!(gate["status"]["verdict"], "failed", "{gate}");
    assert!(gate["why"].as_str().unwrap().contains("gain"), "{gate}");

    let (code, body) = get(&file, "/fidelity");
    let listed = json(code, &body);
    assert_eq!(listed["activation"]["n"], 1, "{listed}");
    let numbers = &person(&listed, "ann")["result"]["numbers"];
    assert!(numbers["gain"]["low"].as_f64().unwrap() > 0.0, "{listed}");
    assert!(numbers["spread"]["ratio"].as_f64().is_some(), "{listed}");
    assert!(!numbers["swaps"].as_array().unwrap().is_empty(), "{listed}");

    // The prompt set changes: the next ask closes the gate, before any job runs.
    fx.set(prompts("B"));
    let (code, body) = get(&file, "/fidelity/ann");
    let gate = json(code, &body);
    assert_eq!(gate["open"], false, "{gate}");
    assert_eq!(gate["activation"], 2, "{gate}");
    assert_eq!(gate["status"]["verdict"], "not_tested_yet", "{gate}");

    let (code, body) = get(&file, "/fidelity");
    let listed = json(code, &body);
    let ann = person(&listed, "ann");
    assert_eq!(ann["waiting"]["waiting"], "queued", "{listed}");
    assert_eq!(ann["history"][0]["verdict"], "passed", "{listed}");
}

#[test]
fn unwired_every_gate_is_closed() {
    let root = folder("fidelity-unwired");
    let clock = Arc::new(ManualClock::new(t0()));
    let running = start(options(&root, &clock).routes(vec![
        server::core_routes(),
        server::fidelity_routes::routes::<Unwired>(),
    ]));
    let file = running.info().clone();

    let (code, body) = get(&file, "/fidelity/ann");
    let gate = json(code, &body);
    assert_eq!(gate["open"], false, "{gate}");
    assert_eq!(gate["status"]["waiting"]["waiting"], "no_setup", "{gate}");
    assert_eq!(
        gate["why"], "no model and prompt set are wired yet",
        "{gate}"
    );

    let (code, body) = get(&file, "/fidelity");
    let listed = json(code, &body);
    assert_eq!(listed["activation"], Value::Null, "{listed}");
    assert_eq!(listed["people"], serde_json::json!([]), "{listed}");
}
